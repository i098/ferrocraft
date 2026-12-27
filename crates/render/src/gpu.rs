//! wgpu device, pipelines and frame rendering.

use crate::animation::{Animation, Animator};
use crate::assets::{decode_png, missing_tile, padded, AssetSource, Atlas, Font, Image, PAD};
use crate::biome::{temperature, PLAINS_TEMPERATURE};
use crate::blockent::{BlockEntities, Tex};
use crate::crack;
use crate::entity::{self, EntityDraw, Skins};
use crate::hand::{self, Hand, HeldKind};
use crate::mesh::{index, MeshData, Vertex, AROUND, HEIGHT};
use crate::mesher::{Done, Job, Mesher, SharedBiomes, SharedBlocks, SharedLight};
use crate::particles::Quads;
use crate::post::Post;
use crate::sky::{
    build_clouds, build_end_sky, build_sky, Dimension, EnvTexture, Environment, SkyGeometry,
    SkyState, ENV_H, ENV_W,
};
use crate::weather::{build_precipitation, precipitation_height, rain_radius};
use crate::{Camera, ChunkBlocks, Quad};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use wgpu::util::DeviceExt;
#[path = "mod_probe.rs"]
mod mod_probe;

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// `Vertex` as the world pipelines read it.
const WORLD_ATTRS: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32x2];
const CLEAR_COLOR: [f64; 3] = [0.0; 3];
/// Eye height of the standing player; rain is centred on the feet.
const EYE_HEIGHT: f64 = 1.62;
const OFFSCREEN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// `RenderGlobal.drawSelectionBoundingBox`: 6 vertices per edge (a 2 px wide quad), black at 40% alpha.
const SELECTION_VERTICES: u32 = 72;
const SELECTION_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 0.4];
const PARTICLE_SHEET: &str = "textures/particle/particles.png";
const EXPLOSION_SHEET: &str = "textures/entity/explosion.png";
const FOOTPRINT_SHEET: &str = "textures/particle/footprint.png";
/// Outstanding mesh tasks (queued, running or waiting for upload); `ChunkRenderDispatcher.pendingTasks` holds 100.
/// More workers need more queued tasks to stay busy, so the cap grows with the pool.
const MAX_PENDING_MESHES: usize = 100;
const PENDING_MESHES_PER_WORKER: usize = 8;
/// `RenderGlobal.END_SKY_TEXTURES`, relative to `assets/minecraft`.
const END_SKY_TEXTURE: &str = "textures/environment/end_sky.png";

/// Chunks whose translucent quads are sorted again each time the camera moves a block (`RenderGlobal`).
const RESORTED_CHUNKS: usize = 15;
/// Least time per frame for uploading finished meshes, at least one; vanilla `runTasksUntil` stops at the frame's
/// finish time. Slow frames get a quarter of the last frame, so a large render distance still loads quickly.
const UPLOAD_BUDGET: std::time::Duration = std::time::Duration::from_millis(2);

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    fog_color: [f32; 4],
    /// Fog start, fog end, sun brightness, torch flicker factor.
    fog: [f32; 4],
    screen: [f32; 4],
    /// The tint a hit entity is mixed with: red, green, blue, strength.
    hurt: [f32; 4],
    /// The dimension's light: lowest light table value, 1 in the End (`updateLightMap` replaces the colour there).
    dim: [f32; 4],
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

/// Chunk rings around the eye whose occlusion solids include the 2 x 2 column areas.
const FINE_SOLIDS: i32 = 4;

/// Whether `p` lies in the box `min..max` (half-open).
fn inside(p: [f32; 3], min: [f32; 3], max: [f32; 3]) -> bool {
    (0..3).all(|a| min[a] <= p[a] && p[a] < max[a])
}

/// The top part of the height run `[low, high)` that lies in a run of shown sections (bit `sy` of `shown`),
/// or `None` when its top section does not draw.
fn shown_span([low, high]: [u8; 2], shown: u32) -> Option<(i32, i32)> {
    let shown = |y: i32| shown >> (y >> 4) & 1 == 1;
    let (low, mut high) = (i32::from(low), i32::from(high));
    while high > low && !shown(high - 1) {
        high = (high - 1) & !15;
    }
    let mut bottom = high;
    while bottom > low && shown(bottom - 1) {
        bottom = ((bottom - 1) & !15).max(low);
    }
    (bottom < high).then_some((bottom, high))
}

/// An opaque chunk draw: chunk key, mesh, and the index ranges of its 16 sections.
type OpaqueDraw<'a> = ((i32, i32), &'a GpuMesh, &'a [u32; 17]);

#[derive(Default)]
struct ChunkMesh {
    /// The opaque mesh is on the main device: always without split devices, else for a chunk
    /// that was near the eye at upload, see `split::near`.
    main: bool,
    opaque: Option<GpuMesh>,
    water: Option<GpuMesh>,
    /// Quad order of `water`, resorted as the camera moves.
    order: Option<crate::sort::QuadOrder>,
    light: Option<crate::light::Light>,
    vis: [u64; 16],
    drawn: u16,
    /// Opaque index range of each section, see [`crate::mesh::Meshes::sections`].
    sections: [u32; 17],
    /// See [`crate::mesh::Meshes::solid`].
    solid: Vec<[u8; 2]>,
    /// See [`crate::mesh::Meshes::bounds`].
    bounds: [[[f32; 3]; 2]; 16],
}

/// What a held compass or clock needs to pick another strip frame.
struct Strip {
    id: i16,
    image: Image,
    display: hand::Mat,
}

/// The resolved model of the held item.
enum Held {
    /// The block mesh and the `firstperson` display transform of its item model.
    Block(MeshData, hand::Mat),
    /// Extruded sprite and its item texture, bound with the hand globals.
    Flat(Box<hand::Flat>, wgpu::BindGroup, Strip),
    /// A built-in item uses tile-entity geometry and its own texture.
    BuiltIn(MeshData, hand::Mat, wgpu::BindGroup),
    /// No model (unknown item): nothing is drawn.
    Nothing,
}

/// Which texture the hand geometry samples.
#[derive(Clone, Copy)]
enum HandTex {
    Skin,
    Atlas,
    Item,
    BuiltIn,
    /// A part of the held map.
    Map(hand::MapTex),
}

enum Target {
    Window {
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
    },
    Offscreen {
        texture: wgpu::Texture,
        width: u32,
        height: u32,
    },
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// With `split`, the last frame: it is presented once the workers draw the next one, so the
    /// main device finishes it while they work. Declared before `target`: it must drop before
    /// its surface.
    presenting: Option<wgpu::SurfaceTexture>,
    target: Target,
    depth: wgpu::TextureView,
    globals: wgpu::Buffer,
    layout_bg: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    world_group: wgpu::BindGroup,
    env_group: wgpu::BindGroup,
    entity_group: wgpu::BindGroup,
    pub(crate) entity_skins: Skins,
    entity_tex: wgpu::Texture,
    entity_mesh: Option<GpuMesh>,
    /// Bodies of invisible entities the viewer sees, blended at `entity::GHOST_ALPHA`.
    ghost_mesh: Option<GpuMesh>,
    /// Slime gel: blended with depth write, drawn after the ghosts.
    gel_mesh: Option<GpuMesh>,
    /// Spider, enderman and dragon eyes: added to the body (`blendFunc(ONE, ONE)`), drawn after the gel.
    eyes_mesh: Option<GpuMesh>,
    /// Chests, signs, skulls and banners, and worn heads, by texture (`block_entities.rs`).
    block_entities: BlockEntities,
    /// Contents of flower pots by position (`blocks::flower_pot_state`).
    pot_states: HashMap<[i32; 3], u16>,
    tile_meshes: Vec<(Tex, GpuMesh)>,
    cart_meshes: Vec<(Tex, GpuMesh)>,
    /// Beacon beams: inner, then outer (`beacon.rs`).
    beam_meshes: [Option<GpuMesh>; 2],
    /// End portal star field: layer 0, then layers 1 to 15 (`portal.rs`).
    portal_meshes: [Option<GpuMesh>; 2],
    head_meshes: Vec<(Tex, GpuMesh)>,
    glint_mesh: Option<GpuMesh>,
    /// The wither armor aura, drawn additively over the wither model.
    aura_mesh: Option<GpuMesh>,
    /// The charged creeper shell, drawn additively like the wither aura.
    charge_mesh: Option<GpuMesh>,
    /// The additive white flash of primed TNT.
    flash_mesh: Option<GpuMesh>,
    /// Item models for held and dropped items, by `(id, damage)`.
    pub(crate) item_models: entity::item::Models,
    dials: hand::DialTurns,
    frame_compasses: entity::hanging::Compasses,
    /// Wood models of item frames, read the first time one is drawn.
    frames: Option<entity::hanging::Frames>,
    /// Colour index bytes of each received map, 128x128.
    maps: HashMap<i32, Vec<u8>>,
    /// Decorations of each received map (`MapData.mapDecorations`).
    map_icons: entity::hanging::MapIcons,
    /// Held and dropped item meshes: the block atlas (`None`) or the sprite texture they sample.
    item_meshes: Vec<(Option<String>, GpuMesh)>,
    fires: Vec<entity::fire::Fire>,
    /// Name tag quads: drawn inside the world pass, before the fire (`Render.doRender` before `doRenderShadowAndFire`).
    tag_quads: Vec<Quad>,
    on_fire: bool,
    fire_frames: [u32; 2],
    fire_pipe: wgpu::RenderPipeline,
    shadow_pipe: wgpu::RenderPipeline,
    /// `GameSettings.entityShadows`.
    entity_shadows: bool,
    shadows: Vec<entity::shadow::Caster>,
    shadow_view: Option<[f64; 3]>,
    opaque_pipe: wgpu::RenderPipeline,
    water_pipe: wgpu::RenderPipeline,
    /// `TRANSLUCENT` chunk layer: blended like `water_pipe`, but back faces culled as vanilla does.
    translucent_pipe: wgpu::RenderPipeline,
    sky_pipe: wgpu::RenderPipeline,
    sky_add_pipe: wgpu::RenderPipeline,
    sky_fog_pipe: wgpu::RenderPipeline,
    cloud_pipe: wgpu::RenderPipeline,
    /// `renderCloudsFancy` first pass: `colorMask(false, ...)`, depth only.
    cloud_depth_pipe: wgpu::RenderPipeline,
    hand_pipe: wgpu::RenderPipeline,
    line_pipe: wgpu::RenderPipeline,
    /// `renderMiningProgress` blend: source times destination, twice.
    crack_pipe: wgpu::RenderPipeline,
    selection: Option<[f64; 6]>,
    /// World-space line list that the mod host drew (hitboxes).
    lines: Vec<Vertex>,
    /// Blocks with a crack stage `0..=9` for the next frames.
    cracks: Vec<([i32; 3], u8)>,
    /// Lightning bolts `(position, seed)` for the next frames.
    bolts: Vec<([f64; 3], i64)>,
    bolt_pipe: wgpu::RenderPipeline,
    /// Inner beacon beam: opaque, unlit, no culling. `beam_glow_pipe` is the outer beam, blended without depth writes.
    beam_pipe: wgpu::RenderPipeline,
    beam_glow_pipe: wgpu::RenderPipeline,
    /// End portal star field: layer 0 alpha blended, layers 1 to 15 added; both unlit, depth tested, back faces culled.
    portal_sky_pipe: wgpu::RenderPipeline,
    portal_add_pipe: wgpu::RenderPipeline,
    /// `LayerWitherAura` and `LayerCreeperCharge`: `blendFunc(ONE, ONE)`, depth tested, depth written (`depthMask(!invisible)`), no culling.
    aura_pipe: wgpu::RenderPipeline,
    selection_pipe: wgpu::RenderPipeline,
    /// Entity models: opaque like `opaque_pipe`, but with no culling, as `RendererLivingEntity.doRender` calls `disableCull`.
    entity_pipe: wgpu::RenderPipeline,
    /// Translucent entity bodies and slime gel: blended, depth written, no culling.
    entity_blend_pipe: wgpu::RenderPipeline,
    /// Invisible-body ghosts: blended, no culling, no depth write (`depthMask(false)`).
    entity_ghost_pipe: wgpu::RenderPipeline,
    entity_add_pipe: wgpu::RenderPipeline,
    border_pipe: wgpu::RenderPipeline,
    /// The world border to draw, if any.
    border: Option<crate::Border>,
    hand_glint_pipe: wgpu::RenderPipeline,
    hand_globals: wgpu::Buffer,
    /// [`Globals`] of the clouds: the same values with the cloud far plane.
    cloud_globals: wgpu::Buffer,
    cloud_group: wgpu::BindGroup,
    hand_atlas_group: wgpu::BindGroup,
    /// `drawDebugAxes`: the F3 axes in place of the crosshair.
    axes: axes::Axes,
    /// Atlas at level 0 only for dropped and held items: vanilla draws them with `setBlurMipmap(false, false)`.
    item_group: wgpu::BindGroup,
    /// Player skin and its height in pixels; `None` without assets.
    hand_skin: Option<(wgpu::BindGroup, u32)>,
    /// The slim (Alex) skin of the hand.
    hand_skin_slim: Option<wgpu::BindGroup>,
    rain_group: Option<wgpu::BindGroup>,
    snow_group: Option<wgpu::BindGroup>,
    hand: Option<Hand>,
    hand_glint_group: Option<wgpu::BindGroup>,
    /// Hand-bound bind groups of the map textures: `map/{id}`, the icons and the background.
    hand_groups: HashMap<String, wgpu::BindGroup>,
    held: Option<(HeldKind, Held)>,
    /// Camera-relative particle quads for the next frame.
    particles: Quads,
    /// Indexed by `Blend as usize`.
    gui_pipes: [wgpu::RenderPipeline; 4],
    /// GUI textures by path, loaded on first use.
    textures: HashMap<String, wgpu::BindGroup>,
    /// Icon texture path of item `(id, damage)`, `None` when its model is not a flat sprite.
    item_textures: HashMap<(i16, i16), Option<String>>,
    /// `panorama_0..5.png`, decoded on the first title-screen frame.
    panorama_faces: Option<[Image; 6]>,
    source: Option<AssetSource>,
    atlas: Arc<Atlas>,
    atlas_tex: wgpu::Texture,
    /// Mip levels below 0 that `atlas_tex` holds (`GameSettings.mipmapLevels`, capped by the atlas; starts at the most it has).
    mip_levels: u32,
    atlas_clock: Animator,
    animations: Vec<Animation>,
    /// `Environment.ticks` of the last frame; the difference is the client ticks to animate.
    animated_to: Option<u64>,
    fog_light: crate::sky::fog_light::FogLight,
    font: Option<Font>,
    env_tex: EnvTexture,
    environment: Environment,
    mod_look: mod_probe::Look,
    /// The loaded `shaders/post` effect and whether it runs (F4, `useShader`).
    post: Option<Post>,
    post_on: bool,
    /// The spectator outline pass; loaded when first asked for.
    outline: outline::Slot,
    blocks: HashMap<(i32, i32), SharedBlocks>,
    /// Biome ids per chunk column, `z << 4 | x`.
    biomes: HashMap<(i32, i32), SharedBiomes>,
    /// Light the server sent per chunk; a chunk leaves it when one of its blocks changes.
    lights: HashMap<(i32, i32), SharedLight>,
    meshes: HashMap<(i32, i32), ChunkMesh>,
    /// Meshes uploaded since the last [`Renderer::take_chunk_updates`], `RenderChunk.renderChunksUpdated`.
    chunk_updates: u32,
    /// Where the translucent quads were last sorted, `RenderGlobal.prevRenderSortX`.
    sort_pos: [f64; 3],
    gpu: crate::gpu_info::GpuInfo,
    mesher: Mesher,
    /// Chunks to remesh on the workers.
    dirty: HashSet<(i32, i32)>,
    /// Start of the last mesh flush, for the frame time that sizes the upload budget.
    last_flush: std::time::Instant,
    smooth_lighting: bool,
    fancy_graphics: bool,
    /// Chunks to remesh on the render thread this frame (a block changed in them), as vanilla `rebuildSync`.
    urgent: HashSet<(i32, i32)>,
    /// Newest mesh job per chunk; a result with another generation is stale.
    pending: HashMap<(i32, i32), u64>,
    next_generation: u64,
    screenshot_requested: bool,
    screenshot: Option<(u32, u32, Vec<u8>)>,
    /// Worker devices that draw the opaque chunks on a software adapter.
    split: Option<split::Split>,
    prev_depth: Option<crate::occlude::PrevDepth>,
    /// The eye chunk of the last `flush_meshes`: a move to another chunk remeshes the chunks
    /// that change between the main and the split devices.
    eye_chunk: (i32, i32),
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GuiVertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

impl Renderer {
    /// Window renderer. `assets` is the 1.8.9 client jar or an extracted assets directory, with
    /// any resource packs over it; `None` draws flat colors and no text. `view_chunks`, the render
    /// distance, sizes the split world pass.
    // shortcut: a later render distance change keeps this size; rebuild the split if that costs fps.
    pub fn new(
        window: Arc<winit::window::Window>,
        assets: Option<AssetSource>,
        view_chunks: u32,
    ) -> Renderer {
        let size = window.inner_size();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window).expect("create surface");
        let (adapter, device, queue) =
            pollster::block_on(request_device(&instance, Some(&surface)));
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("surface supported");
        // Colors are authored in display space like vanilla, so avoid an sRGB surface.
        config.format = config.format.remove_srgb_suffix();
        config.view_formats.clear();
        if surface
            .get_capabilities(&adapter)
            .usages
            .contains(wgpu::TextureUsages::COPY_SRC)
        {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        // `FERROCRAFT_VSYNC=0` picks Immediate or Mailbox where the surface has them (vanilla: VSync off).
        config.present_mode =
            present_mode(!std::env::var("FERROCRAFT_VSYNC").is_ok_and(|v| v == "0"));
        surface.configure(&device, &config);
        let format = config.format;
        let gpu = crate::gpu_info::GpuInfo::from_adapter(&adapter.get_info());
        let mut r = Self::build(
            device,
            queue,
            Target::Window { surface, config },
            format,
            assets,
        );
        r.gpu = gpu;
        r.split = split::Split::new(
            &adapter,
            &r.device,
            format,
            &r.atlas,
            r.mip_levels,
            r.size(),
            view_chunks,
        );
        r
    }

    /// Headless renderer that draws into an RGBA texture (tests, screenshots).
    pub fn new_offscreen(width: u32, height: u32, assets: Option<&Path>) -> Renderer {
        Self::new_offscreen_from(width, height, assets.and_then(AssetSource::open))
    }

    /// [`Renderer::new_offscreen`] over an opened source, such as resource packs over the jar.
    pub fn new_offscreen_from(width: u32, height: u32, source: Option<AssetSource>) -> Renderer {
        // One process-wide instance, never dropped, and serialized device creation: parallel
        // tests that each create and destroy a Vulkan instance crash lavapipe (issue #129).
        static INSTANCE: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        static CREATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let instance = INSTANCE.get_or_init(wgpu::Instance::default);
        let (adapter, device, queue) = {
            let _guard = CREATE.lock().unwrap_or_else(|e| e.into_inner());
            pollster::block_on(request_device(instance, None))
        };
        let texture = offscreen_texture(&device, width, height);
        let mut r = Self::build(
            device,
            queue,
            Target::Offscreen {
                texture,
                width,
                height,
            },
            OFFSCREEN,
            source,
        );
        r.gpu = crate::gpu_info::GpuInfo::from_adapter(&adapter.get_info());
        r
    }

    fn build(
        device: wgpu::Device,
        queue: wgpu::Queue,
        target: Target,
        format: wgpu::TextureFormat,
        mut source: Option<AssetSource>,
    ) -> Renderer {
        let mut atlas = source.as_mut().map_or_else(Atlas::flat, Atlas::from_assets);
        let mut animations = std::mem::take(&mut atlas.animations);
        let atlas = Arc::new(atlas);
        let font = source.as_mut().and_then(Font::load);
        let env_tex = EnvTexture::load(source.as_mut());
        let entity_skins = source.as_mut().map_or_else(Skins::flat, Skins::from_assets);
        if font.is_none() {
            eprintln!(
                "ferrocraft-render: no textures/font/ascii.png in the assets; text is not drawn"
            );
        }

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let hand_globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hand globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut load_png = |name: &str| {
            source
                .as_mut()
                .and_then(|s| s.read(&format!("assets/minecraft/textures/{name}.png")))
                .and_then(|b| decode_png(&b))
        };
        let rain_img = load_png("environment/rain");
        let snow_img = load_png("environment/snow");
        let skin_img = load_png("entity/steve");
        let slim_img = load_png("entity/alex");
        let mip_levels = atlas.max_levels();
        for animation in &mut animations {
            animation.set_levels(atlas.tile as usize, mip_levels);
        }
        let atlas_tex = create_atlas_texture(&device, &queue, &atlas, mip_levels);
        let atlas_view = atlas_tex.create_view(&Default::default());
        let env_view = upload_texture(&device, &queue, ENV_W, ENV_H, &env_tex.rgba);
        let entity_tex = create_texture(
            &device,
            &queue,
            Skins::width(),
            Skins::height(),
            &entity_skins.atlas(),
        );
        let entity_view = entity_tex.create_view(&Default::default());
        let sampler = device.create_sampler(&atlas_sampler());
        let layout_bg = world_layout(&device);
        let world_group = bind_group(&device, &layout_bg, &globals, &sampler, &atlas_view);
        let env_group = bind_group(&device, &layout_bg, &globals, &sampler, &env_view);
        let cloud_globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cloud globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cloud_group = bind_group(&device, &layout_bg, &cloud_globals, &sampler, &env_view);
        let view_of = |img: &Image| {
            upload_texture(
                &device,
                &queue,
                img.width as u32,
                img.height as u32,
                &img.rgba,
            )
        };
        let flat_view = level_zero_view(&atlas_tex);
        let item_group = bind_group(&device, &layout_bg, &globals, &sampler, &flat_view);
        let hand_atlas_group = bind_group(&device, &layout_bg, &hand_globals, &sampler, &flat_view);
        let hand_skin = skin_img.map(|img| {
            let view = view_of(&img);
            (
                bind_group(&device, &layout_bg, &hand_globals, &sampler, &view),
                img.height as u32,
            )
        });
        let hand_skin_slim = slim_img
            .map(|img| bind_group(&device, &layout_bg, &hand_globals, &sampler, &view_of(&img)));
        let rain_group =
            rain_img.map(|img| bind_group(&device, &layout_bg, &globals, &sampler, &view_of(&img)));
        let snow_group =
            snow_img.map(|img| bind_group(&device, &layout_bg, &globals, &sampler, &view_of(&img)));
        let entity_group = bind_group(&device, &layout_bg, &globals, &sampler, &entity_view);
        let entity_atlas = bind_group(&device, &layout_bg, &globals, &sampler, &entity_view);
        let block_atlas = bind_group(&device, &layout_bg, &globals, &sampler, &flat_view);
        let [opaque_pipe, water_pipe, translucent_pipe, sky_pipe, sky_add_pipe, sky_fog_pipe, cloud_pipe, cloud_depth_pipe, hand_pipe, line_pipe, axes_pipe, crack_pipe, bolt_pipe, fire_pipe, shadow_pipe, hand_glint_pipe, border_pipe, beam_pipe, beam_glow_pipe, portal_sky_pipe, portal_add_pipe, aura_pipe, selection_pipe, entity_pipe, entity_blend_pipe, entity_ghost_pipe, entity_add_pipe] =
            build_pipelines(&device, &layout_bg, format);
        let axes = axes::Axes::new(&device, &layout_bg, &sampler, &flat_view, axes_pipe);
        let gui_pipes = gui_pipelines(&device, &layout_bg, format);

        let (w, h) = target_size(&target);
        let depth = depth_view(&device, w, h);
        Renderer {
            device,
            queue,
            target,
            depth,
            globals,
            layout_bg,
            sampler,
            world_group,
            env_group,
            entity_group,
            entity_skins,
            entity_tex,
            entity_mesh: None,
            ghost_mesh: None,
            gel_mesh: None,
            eyes_mesh: None,
            block_entities: BlockEntities::default(),
            pot_states: HashMap::new(),
            tile_meshes: Vec::new(),
            cart_meshes: Vec::new(),
            beam_meshes: [None, None],
            portal_meshes: [None, None],
            head_meshes: Vec::new(),
            glint_mesh: None,
            aura_mesh: None,
            charge_mesh: None,
            flash_mesh: None,
            item_models: HashMap::new(),
            dials: hand::DialTurns::default(),
            frame_compasses: HashMap::new(),
            frames: None,
            maps: HashMap::new(),
            map_icons: HashMap::new(),
            item_meshes: Vec::new(),
            fires: Vec::new(),
            tag_quads: Vec::new(),
            on_fire: false,
            fire_frames: [0; 2],
            fire_pipe,
            shadow_pipe,
            entity_shadows: true,
            shadows: Vec::new(),
            shadow_view: None,
            opaque_pipe,
            water_pipe,
            translucent_pipe,
            sky_pipe,
            sky_add_pipe,
            sky_fog_pipe,
            cloud_pipe,
            cloud_depth_pipe,
            hand_pipe,
            line_pipe,
            crack_pipe,
            cracks: Vec::new(),
            bolt_pipe,
            beam_pipe,
            beam_glow_pipe,
            portal_sky_pipe,
            portal_add_pipe,
            aura_pipe,
            entity_blend_pipe,
            entity_ghost_pipe,
            entity_add_pipe,
            selection_pipe,
            entity_pipe,
            border_pipe,
            border: None,
            hand_glint_pipe,
            bolts: Vec::new(),
            selection: None,
            lines: Vec::new(),
            hand_globals,
            cloud_globals,
            cloud_group,
            hand_atlas_group,
            axes,
            item_group,
            hand_skin,
            hand_skin_slim,
            rain_group,
            snow_group,
            hand: None,
            hand_glint_group: None,
            hand_groups: HashMap::new(),
            held: None,
            particles: Quads::default(),
            gui_pipes,
            textures: HashMap::from([
                (entity::gui::ATLAS.to_owned(), entity_atlas),
                (entity::gui::BLOCK_ATLAS.to_owned(), block_atlas),
            ]),
            item_textures: HashMap::new(),
            panorama_faces: None,
            source,
            mesher: Mesher::new(atlas.clone()),
            atlas,
            atlas_tex,
            mip_levels,
            atlas_clock: Animator::default(),
            animations,
            animated_to: None,
            fog_light: Default::default(),
            font,
            env_tex,
            environment: Environment::default(),
            mod_look: Default::default(),
            post: None,
            post_on: false,
            outline: outline::Slot::Idle,
            blocks: HashMap::new(),
            biomes: HashMap::new(),
            lights: HashMap::new(),
            meshes: HashMap::new(),
            chunk_updates: 0,
            sort_pos: [0.0; 3],
            gpu: Default::default(),
            dirty: HashSet::new(),
            last_flush: std::time::Instant::now(),
            smooth_lighting: true,
            fancy_graphics: true,
            urgent: HashSet::new(),
            pending: HashMap::new(),
            next_generation: 0,
            screenshot_requested: false,
            screenshot: None,
            split: None,
            prev_depth: None,
            eye_chunk: (0, 0),
            presenting: None,
        }
    }

    /// Glyph widths of the vanilla font; `None` without assets.
    pub fn font(&self) -> Option<&Font> {
        self.font.as_ref()
    }

    /// `FontRenderer.setUnicodeFlag`; returns whether it changed.
    pub fn set_force_unicode(&mut self, on: bool) -> bool {
        self.font
            .as_mut()
            .is_some_and(|f| std::mem::replace(&mut f.force_unicode, on) != on)
    }

    /// Lightning bolts `(position, seed)` to draw: see [`crate::Bolts::shapes`].
    pub fn set_lightning(&mut self, bolts: Vec<([f64; 3], i64)>) {
        self.bolts = bolts;
    }

    /// The world border walls for the next frames; `None` draws none.
    pub fn set_border(&mut self, border: Option<crate::Border>) {
        self.border = border;
    }

    /// `drawDebugAxes` for the next frames: F3 without reduced debug and without `hideGUI`.
    pub fn set_debug_axes(&mut self, on: bool) {
        self.axes.on = on;
    }

    /// Block outline for the next frames: a world-space box `[x0, y0, z0, x1, y1, z1]`.
    pub fn set_selection(&mut self, selection: Option<[f64; 6]>) {
        self.selection = selection;
    }

    /// Lines for the next frames, each `(from, to, argb)` in world space; an empty list draws none.
    pub fn set_lines(&mut self, lines: Vec<([f64; 3], [f64; 3], u32)>) {
        self.lines = lines
            .into_iter()
            .flat_map(|(a, b, argb)| {
                let color = [16, 8, 0, 24].map(|s| ((argb >> s) & 0xff) as f32 / 255.0);
                [a, b].map(|p| Vertex {
                    pos: p.map(|v| v as f32),
                    uv: [0.0; 2],
                    color,
                    light: [1.0; 2],
                })
            })
            .collect();
    }

    /// Blocks being mined, with their destroy stage in `0..=9`: the local target and other players' `BlockBreakAnim`.
    pub fn set_cracks(&mut self, cracks: Vec<([i32; 3], u8)>) {
        self.cracks = cracks;
    }

    /// One mesh per destroy stage in use, with the stage texture's name.
    fn crack_meshes(&mut self) -> Vec<(String, GpuMesh)> {
        let mut out = Vec::new();
        for stage in 0..10u8 {
            let mut verts = Vec::new();
            for &(at, _) in self.cracks.iter().filter(|c| c.1 == stage) {
                let at_block = |x: i32, y: i32, z: i32| match self
                    .blocks
                    .get(&(x.div_euclid(16), z.div_euclid(16)))
                {
                    Some(d) if (0..HEIGHT as i32).contains(&y) => {
                        d[index(
                            x.rem_euclid(16) as usize,
                            y as usize,
                            z.rem_euclid(16) as usize,
                        )]
                    }
                    _ => 0,
                };
                verts.extend(crack::quads(
                    at,
                    at_block(at[0], at[1], at[2]),
                    &at_block,
                    &self.atlas.models,
                    self.fancy_graphics,
                ));
            }
            let tex = format!("textures/blocks/destroy_stage_{stage}.png");
            if let Some(m) = self.upload_mesh(quad_mesh(verts), [0.0; 3]) {
                self.load_texture(&tex);
                out.push((tex, m));
            }
        }
        out
    }

    /// Switches the window between vsync and no vsync; offscreen renderers ignore it.
    pub fn set_vsync(&mut self, on: bool) {
        self.present_pending();
        if let Target::Window { surface, config } = &mut self.target {
            config.present_mode = present_mode(on);
            surface.configure(&self.device, config);
        }
    }

    /// `Minecraft.isAmbientOcclusionEnabled` (`ao != 0`); remeshes every chunk when it changes.
    pub fn set_smooth_lighting(&mut self, on: bool) {
        if self.smooth_lighting != on {
            self.smooth_lighting = on;
            self.dirty.extend(self.blocks.keys().copied());
        }
    }

    /// `GameSettings.fancyGraphics`: leaves and the rain radius change; remeshes every chunk when it changes.
    pub fn set_fancy_graphics(&mut self, on: bool) {
        if self.fancy_graphics != on {
            self.fancy_graphics = on;
            self.dirty.extend(self.blocks.keys().copied());
        }
    }

    /// Captures the next rendered frame for [`Renderer::take_screenshot`].
    pub fn request_screenshot(&mut self) {
        self.screenshot_requested = true;
    }

    /// The captured frame as `(width, height, rgba8)`; `None` when none was captured or the
    /// surface cannot be read back.
    pub fn take_screenshot(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        self.screenshot.take()
    }

    /// `RenderChunk.renderChunksUpdated`: meshes uploaded since the last call.
    pub fn take_chunk_updates(&mut self) -> u32 {
        std::mem::take(&mut self.chunk_updates)
    }

    /// `GL_VENDOR`, `GL_RENDERER` and `GL_VERSION` of the adapter.
    pub fn gpu_info(&self) -> &crate::gpu_info::GpuInfo {
        &self.gpu
    }

    /// Target size in pixels.
    pub fn size(&self) -> (u32, u32) {
        target_size(&self.target)
    }

    /// Upload `tex` the first time a quad names it: white for `""`, the missing tile when absent.
    fn load_texture(&mut self, tex: &str) {
        if self.textures.contains_key(tex) {
            return;
        }
        let image = if tex.is_empty() {
            Image {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            }
        } else if let Some(banner) = crate::blockent::parse_banner_key(tex) {
            self.banner_item_image(&banner).unwrap_or_else(missing_tile)
        } else if let Some(timer) = tex.strip_prefix("panorama:").and_then(|t| t.parse().ok()) {
            // A new timer replaces the frame before it.
            self.textures.retain(|k, _| !k.starts_with("panorama:"));
            let faces = self.panorama_faces.get_or_insert_with(|| {
                std::array::from_fn(|i| {
                    let path =
                        format!("assets/minecraft/textures/gui/title/background/panorama_{i}.png");
                    self.source
                        .as_mut()
                        .and_then(|s| s.read(&path))
                        .and_then(|b| decode_png(&b))
                        .unwrap_or_else(missing_tile)
                })
            });
            crate::panorama::render(faces, timer)
        } else {
            let path = format!("assets/minecraft/{tex}");
            let image = self
                .source
                .as_mut()
                .and_then(|s| s.read(&path))
                .and_then(|b| decode_png(&b));
            image.unwrap_or_else(|| {
                eprintln!("ferrocraft-render: missing {path}");
                missing_tile()
            })
        };
        self.insert_texture(tex, &image);
    }

    /// Uploads `image` as texture `tex`, replacing an earlier one.
    fn insert_texture(&mut self, tex: &str, image: &Image) {
        let view = upload_texture(
            &self.device,
            &self.queue,
            image.width as u32,
            image.height as u32,
            &image.rgba,
        );
        // `shadow.png.mcmeta` requests blur and clamp, and `rotateAndBlurSkybox` sets GL_LINEAR, instead of the atlas sampler.
        let shadow_sampler =
            (tex == entity::shadow::TEXTURE || tex.starts_with("panorama:")).then(|| {
                self.device.create_sampler(&wgpu::SamplerDescriptor {
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                })
            });
        let group = bind_group(
            &self.device,
            &self.layout_bg,
            &self.globals,
            shadow_sampler.as_ref().unwrap_or(&self.sampler),
            &view,
        );
        if tex == entity::GLINT_TEXTURE {
            self.hand_glint_group = Some(bind_group(
                &self.device,
                &self.layout_bg,
                &self.hand_globals,
                &self.sampler,
                &view,
            ));
        }
        if tex.starts_with("map/") || tex == hand::ICONS_TEXTURE || tex == hand::BACKGROUND_TEXTURE
        {
            let group = bind_group(
                &self.device,
                &self.layout_bg,
                &self.hand_globals,
                &self.sampler,
                &view,
            );
            self.hand_groups.insert(tex.to_owned(), group);
        }
        self.textures.insert(tex.to_owned(), group);
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.present_pending();
        let (w, h) = (width.max(1), height.max(1));
        match &mut self.target {
            Target::Window { surface, config } => {
                config.width = w;
                config.height = h;
                surface.configure(&self.device, config);
            }
            Target::Offscreen {
                texture,
                width,
                height,
            } => {
                *texture = offscreen_texture(&self.device, w, h);
                (*width, *height) = (w, h);
            }
        }
        self.depth = depth_view(&self.device, w, h);
        self.prev_depth = None;
        if let Some(post) = &mut self.post {
            post.resize(&self.device, &self.queue, w, h);
        }
        self.resize_outline(w, h);
    }

    pub fn upload_chunk(&mut self, chunk: &impl ChunkBlocks) {
        let mut data = vec![0u16; 16 * 16 * HEIGHT];
        for y in 0..HEIGHT {
            for z in 0..16 {
                for x in 0..16 {
                    data[index(x, y, z)] = chunk.block(x, y, z);
                }
            }
        }
        let key = (chunk.chunk_x(), chunk.chunk_z());
        // The server sends a pot's contents in its block entity, so `set_block` holds them; a re-upload keeps them.
        overlay_pots(&mut self.pot_states, key, &mut data);
        self.block_entities
            .load_chunk(key.0, key.1, |x, y, z| data[index(x, y, z)]);
        match crate::mesher::server_light(chunk, &data) {
            Some(l) => self.lights.insert(key, l),
            None => self.lights.remove(&key),
        };
        self.blocks.insert(key, Arc::new(data));
        self.biomes.insert(
            key,
            Arc::new(std::array::from_fn(|i| chunk.biome(i & 15, i >> 4))),
        );
        self.mark_around(key);
    }

    pub fn remove_chunk(&mut self, x: i32, z: i32) {
        self.blocks.remove(&(x, z));
        self.block_entities.remove_chunk(x, z);
        self.pot_states
            .retain(|p, _| (p[0].div_euclid(16), p[2].div_euclid(16)) != (x, z));
        self.biomes.remove(&(x, z));
        self.lights.remove(&(x, z));
        self.meshes.remove(&(x, z));
        self.pending.remove(&(x, z));
        self.mark_neighbors((x, z));
    }

    pub fn clear_chunks(&mut self) {
        self.block_entities.clear();
        self.drop_chunk_meshes();
    }

    /// Drops the chunk data and meshes but keeps the block entity data, for a re-upload of every chunk.
    pub fn drop_chunk_meshes(&mut self) {
        self.blocks.clear();
        self.biomes.clear();
        self.lights.clear();
        self.meshes.clear();
        self.dirty.clear();
        self.urgent.clear();
        self.pending.clear();
    }

    /// Apply a single block change at world coordinates.
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
        let key = (x.div_euclid(16), z.div_euclid(16));
        if !(0..HEIGHT as i32).contains(&y) {
            return;
        }
        record_pot(&mut self.pot_states, [x, y, z], state);
        let Some(data) = self.blocks.get_mut(&key) else {
            return;
        };
        let (lx, lz) = (x.rem_euclid(16), z.rem_euclid(16));
        // Copies only while a mesh job still reads the old data.
        Arc::make_mut(data)[index(lx as usize, y as usize, lz as usize)] = state;
        // World.checkLight: the changed column is relit from its blocks from now on.
        self.lights.remove(&key);
        self.block_entities.set_state([x, y, z], state);
        self.mark_around(key);
        // The edited chunk, and a neighbour when the block touches its edge, show the change this frame.
        self.urgent.insert(key);
        for (edge, dx, dz) in [
            (lx == 0, -1, 0),
            (lx == 15, 1, 0),
            (lz == 0, 0, -1),
            (lz == 15, 0, 1),
        ] {
            if edge {
                self.urgent.insert((key.0 + dx, key.1 + dz));
            }
        }
    }

    fn mark_around(&mut self, key: (i32, i32)) {
        self.dirty.insert(key);
        self.mark_neighbors(key);
    }

    fn mark_neighbors(&mut self, (cx, cz): (i32, i32)) {
        // Light crosses chunk edges and corners, so all eight neighbours change.
        self.dirty.extend(AROUND.map(|(dx, dz)| (cx + dx, cz + dz)));
    }

    /// Mesh jobs for the chunks around `near`, nearest first, up to the outstanding-task cap.
    fn dispatch_meshes(&mut self, near: (i32, i32)) {
        let cap = MAX_PENDING_MESHES.max(PENDING_MESHES_PER_WORKER * self.mesher.workers);
        let room = cap.saturating_sub(self.pending.len());
        if room == 0 {
            return;
        }
        let mut keys: Vec<_> = self.dirty.drain().collect();
        keys.retain(|k| self.blocks.contains_key(k));
        let dist = |&(x, z): &(i32, i32)| (x - near.0).pow(2) + (z - near.1).pow(2);
        // Only the nearest `room` keys are sent, so partition them out instead of sorting the whole set.
        if keys.len() > room {
            keys.select_nth_unstable_by_key(room, dist);
            self.dirty.extend(keys.drain(room..));
        }
        keys.sort_unstable_by_key(dist);
        for key in keys {
            let job = self.mesh_job(key);
            self.pending.insert(key, job.generation);
            self.mesher.submit(job);
        }
    }

    fn mesh_job(&mut self, key @ (cx, cz): (i32, i32)) -> Job {
        self.next_generation += 1;
        let get = |k| self.blocks.get(&k).cloned();
        Job {
            key,
            generation: self.next_generation,
            center: self.blocks[&key].clone(),
            neighbors: AROUND.map(|(dx, dz)| get((cx + dx, cz + dz))),
            has_skylight: self.environment.dimension.has_skylight(),
            biomes: std::array::from_fn(|i| {
                let (dx, dz) = (i as i32 % 3 - 1, i as i32 / 3 - 1);
                self.biomes.get(&(cx + dx, cz + dz)).cloned()
            }),
            lights: std::array::from_fn(|i| {
                let (dx, dz) = (i as i32 % 3 - 1, i as i32 / 3 - 1);
                self.lights.get(&(cx + dx, cz + dz)).cloned()
            }),
            smooth: self.smooth_lighting,
            fancy: self.fancy_graphics,
        }
    }

    /// Remesh the chunks of block changes now, dispatch the other dirty chunks to the workers and upload
    /// finished meshes. Offscreen renderers wait for every mesh, so a frame shows the whole world.
    fn flush_meshes(&mut self, cam: &Camera) {
        for key in std::mem::take(&mut self.urgent) {
            self.dirty.remove(&key);
            if self.blocks.contains_key(&key) {
                let job = self.mesh_job(key);
                self.pending.insert(key, job.generation);
                let done = job.run(&self.atlas);
                self.finish_mesh(done, cam.pos);
            }
        }
        let near = (
            (cam.pos[0] / 16.0).floor() as i32,
            (cam.pos[2] / 16.0).floor() as i32,
        );
        if self.split.is_some() && near != self.eye_chunk {
            self.eye_chunk = near;
            let moved = self
                .meshes
                .iter()
                .filter(|(k, m)| m.main != split::near(**k, near));
            self.dirty.extend(moved.map(|(k, _)| *k));
        }
        let wait = matches!(self.target, Target::Offscreen { .. });
        let start = std::time::Instant::now();
        let budget = UPLOAD_BUDGET.max((start - self.last_flush) / 4);
        self.last_flush = start;
        let mut uploaded = false;
        loop {
            if !self.dirty.is_empty() {
                self.dispatch_meshes(near);
            }
            let done = if wait {
                if self.pending.is_empty() {
                    return;
                }
                self.mesher.recv()
            } else if !uploaded || start.elapsed() < budget {
                let Some(done) = self.mesher.try_recv() else {
                    return;
                };
                done
            } else {
                return;
            };
            uploaded = true;
            self.finish_mesh(done, cam.pos);
        }
    }

    /// Upload a finished mesh unless its chunk was removed or queued again since.
    fn finish_mesh(&mut self, done: Done, cam: [f64; 3]) {
        if self.pending.get(&done.key) != Some(&done.generation) {
            return;
        }
        self.pending.remove(&done.key);
        let (cx, cz) = done.key;
        let eye = [cam[0], cam[2]].map(|v| (v / 16.0).floor() as i32);
        let worker = self
            .split
            .as_ref()
            .and_then(|s| s.device(done.key, (eye[0], eye[1])));
        let mut m = done.meshes;
        let origin = [cx as f32 * 16.0, 0.0, cz as f32 * 16.0];
        let order = (!m.water.is_empty()).then(|| crate::sort::QuadOrder::new(&m.water));
        if let Some(order) = &order {
            m.water.indices = order.far_to_near(chunk_relative(cam, origin));
        }
        let mesh = ChunkMesh {
            opaque: Self::upload_mesh_on(worker.unwrap_or(&self.device), m.opaque, origin),
            main: worker.is_none(),
            water: self.upload_mesh(m.water, origin),
            order,
            light: m.light,
            vis: m.vis,
            drawn: m.drawn,
            sections: m.sections,
            solid: m.solid,
            bounds: m.bounds,
        };
        self.meshes.insert(done.key, mesh);
        self.chunk_updates += 1;
    }

    /// `RenderGlobal.renderBlockLayer`: once the camera moved a block since the last sort, the translucent quads of
    /// the 15 nearest chunks are sorted again (`updateTransparencyLater`).
    fn resort_water(&mut self, cam: [f64; 3]) {
        let moved: f64 = (0..3).map(|i| (cam[i] - self.sort_pos[i]).powi(2)).sum();
        if moved <= 1.0 {
            return;
        }
        self.sort_pos = cam;
        let mut keys: Vec<_> = self
            .meshes
            .iter()
            .filter(|(_, m)| m.order.is_some())
            .map(|(k, _)| *k)
            .collect();
        keys.sort_unstable_by(|a, b| chunk_distance(cam, *a).total_cmp(&chunk_distance(cam, *b)));
        for key in keys.into_iter().take(RESORTED_CHUNKS) {
            let m = &self.meshes[&key];
            if let (Some(order), Some(gpu)) = (&m.order, &m.water) {
                let origin = [key.0 as f32 * 16.0, 0.0, key.1 as f32 * 16.0];
                let sorted = order.far_to_near(chunk_relative(cam, origin));
                self.queue
                    .write_buffer(&gpu.indices, 0, bytemuck::cast_slice(&sorted));
            }
        }
    }

    /// The opaque chunk meshes, near to far (`renderInfos` is in flood-fill order).
    fn opaque_near(&self, cam: &Camera) -> Vec<OpaqueDraw<'_>> {
        let mut near: Vec<_> = self
            .meshes
            .iter()
            .filter_map(|(k, m)| m.opaque.as_ref().map(|g| (*k, g, &m.sections)))
            .collect();
        near.sort_by_cached_key(|d| chunk_distance(cam.pos, d.0).to_bits());
        near
    }

    /// Drops from `visible` the sections that solid terrain of nearer chunks hides. `chunks` is near to far.
    /// The solid boxes are the [`ChunkMesh::solid`] runs, cut to the sections that still draw,
    /// of chunks whose four sides have meshes (a face toward a missing chunk may not draw).
    fn occlusion_cull(
        &self,
        cam: &Camera,
        m: [[f32; 4]; 4],
        chunks: &[OpaqueDraw<'_>],
        visible: &mut HashSet<(i32, i32, i32)>,
    ) {
        let feet = [cam.pos[0], cam.pos[2]].map(|v| (v.floor() as i32).div_euclid(16));
        let mut masks: HashMap<(i32, i32), u32> = HashMap::with_capacity(visible.len());
        for &(cx, sy, cz) in visible.iter() {
            *masks.entry((cx, cz)).or_default() |= 1 << sy;
        }
        let (ops, tested) = self.cull_ops(
            [cam.pos[0], cam.pos[1], cam.pos[2]].map(|v| v as f32),
            feet,
            &masks,
            chunks,
        );
        let hidden =
            crate::occlude::cull(m, cam.pos.map(|v| v as f32), self.prev_depth.as_ref(), &ops);
        for (key, _) in tested.iter().zip(hidden).filter(|(_, h)| *h) {
            visible.remove(key);
        }
    }

    /// The near to far [`crate::occlude::Op`]s of `chunks` (see [`Self::occlusion_cull`]) and the section of each test.
    fn cull_ops(
        &self,
        eye: [f32; 3],
        feet: [i32; 2],
        masks: &HashMap<(i32, i32), u32>,
        chunks: &[OpaqueDraw<'_>],
    ) -> (Vec<crate::occlude::Op>, Vec<(i32, i32, i32)>) {
        use crate::occlude::Op;
        let (mut ops, mut tested) = (Vec::new(), Vec::new());
        for &((cx, cz), ..) in chunks {
            let Some(&shown) = masks.get(&(cx, cz)) else {
                continue;
            };
            let (x, z) = (cx as f32 * 16.0, cz as f32 * 16.0);
            let mesh = &self.meshes[&(cx, cz)];
            for (sy, [lo, hi]) in mesh.bounds.iter().enumerate() {
                if shown >> sy & 1 == 1 && mesh.sections[sy] < mesh.sections[sy + 1] {
                    ops.push(Op::Test(
                        [x + lo[0], lo[1], z + lo[2]],
                        [x + hi[0], hi[1], z + hi[2]],
                    ));
                    tested.push((cx, sy as i32, cz));
                }
            }
            let sides = [(1, 0), (-1, 0), (0, 1), (0, -1)];
            if !sides
                .iter()
                .all(|d| self.meshes.contains_key(&(cx + d.0, cz + d.1)))
            {
                continue;
            }
            // The 2 x 2 column areas only near the eye, where they cover whole buffer pixels.
            let first = if (cx - feet[0]).abs().max((cz - feet[1]).abs()) <= FINE_SOLIDS {
                0
            } else {
                64
            };
            for (&run, &(_, at, size)) in mesh.solid[first..]
                .iter()
                .zip(&crate::mesh::SOLID_AREAS[first..])
            {
                if let Some((bottom, high)) = shown_span(run, shown) {
                    let (x0, z0) = (x + f32::from(at[0]), z + f32::from(at[1]));
                    let (x1, z1) = (x0 + f32::from(size[0]), z0 + f32::from(size[1]));
                    let (low, high) = (bottom as f32, high as f32);
                    // Vanilla draws through view-opaque blocks when the eye is inside one (spectator), so those boxes
                    // hide nothing: a face between the eye and the box may not draw.
                    // Vanilla draws through view-opaque blocks when the eye is inside one (spectator), so those boxes
                    // hide nothing: a face between the eye and the box may not draw.
                    if inside(eye, [x0, low, z0], [x1, high, z1]) {
                        return (Vec::new(), Vec::new());
                    }
                    ops.push(Op::Solid([x0, low, z0], [x1, high, z1]));
                }
            }
        }
        (ops, tested)
    }

    /// `setupTerrain`'s flood fill: sections hidden behind opaque terrain do not draw. The grid covers every
    /// mesh, and the eye section is open on all faces (no `getVisibleFacings`), which only draws more.
    fn visible_sections(
        &self,
        cam: &Camera,
        frustum: &crate::cull::Frustum,
    ) -> HashSet<(i32, i32, i32)> {
        let eye = [cam.pos[0], cam.pos[2]].map(|v| (v.floor() as i32).div_euclid(16));
        let reach = self
            .meshes
            .keys()
            .map(|&(x, z)| (x - eye[0]).abs().max((z - eye[1]).abs()))
            .max()
            .unwrap_or(0);
        crate::cull::visible_sections(
            cam,
            frustum,
            (eye[0], eye[1]),
            reach,
            |_, _, _| 0x3f,
            |cx, sy, cz| self.section_visibility(cx, sy, cz),
        )
    }

    fn upload_mesh(&self, data: MeshData, origin: [f32; 3]) -> Option<GpuMesh> {
        Self::upload_mesh_on(&self.device, data, origin)
    }

    fn upload_mesh_on(
        device: &wgpu::Device,
        mut data: MeshData,
        origin: [f32; 3],
    ) -> Option<GpuMesh> {
        if data.is_empty() {
            return None;
        }
        for v in &mut data.vertices {
            for (p, o) in v.pos.iter_mut().zip(origin) {
                *p += o;
            }
        }
        let buf = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        Some(GpuMesh {
            vertices: buf(
                bytemuck::cast_slice(&data.vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            indices: buf(
                bytemuck::cast_slice(&data.indices),
                wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            ),
            count: data.indices.len() as u32,
        })
    }

    /// Replaces the entities drawn each frame: models are meshed here and live until the next call.
    pub fn set_entities(&mut self, draws: &[EntityDraw]) {
        for key in draws.iter().filter_map(|d| d.skin) {
            self.entity_skins.touch(key);
        }
        let mut mesh = entity::build(draws, &self.entity_skins, |p| self.light_at(p));
        let [ghosts, gel, eyes] = entity::take_ghosts(&mut mesh);
        self.ghost_mesh = self.upload_mesh(ghosts, [0.0; 3]);
        self.gel_mesh = self.upload_mesh(gel, [0.0; 3]);
        self.eyes_mesh = self.upload_mesh(eyes, [0.0; 3]);
        self.entity_mesh = self.upload_mesh(mesh, [0.0; 3]);
        let items = self.upload_items(draws);
        let mut glint = entity::build_glint(draws, None);
        self.set_cart_chests(draws);
        let base = glint.vertices.len() as u32;
        glint.vertices.extend(items.vertices);
        glint.indices.extend(items.indices.iter().map(|i| i + base));
        if !glint.is_empty() {
            self.load_texture(entity::GLINT_TEXTURE);
        }
        self.mod_look.recolor_glint(&mut glint);
        self.glint_mesh = self.upload_mesh(glint, [0.0; 3]);
        let aura = entity::build_aura(draws);
        if !aura.is_empty() {
            self.load_texture(entity::WITHER_ARMOR_TEXTURE);
        }
        self.aura_mesh = self.upload_mesh(aura, [0.0; 3]);
        let charge = entity::build_charge(draws);
        if !charge.is_empty() {
            self.load_texture(entity::CREEPER_ARMOR_TEXTURE);
        }
        self.charge_mesh = self.upload_mesh(charge, [0.0; 3]);
        self.shadows.clear();
        self.shadows
            .extend(draws.iter().filter_map(entity::shadow::caster));
        self.fires.clear();
        self.fires.extend(
            draws
                .iter()
                .filter(|d| d.burning)
                .map(|d| entity::fire::Fire {
                    pos: d.pos,
                    size: d.size,
                }),
        );
    }

    /// Held and dropped items, each mesh with the texture it samples; leaves the world group bound.
    fn draw_items<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        for (tex, m) in &self.item_meshes {
            let group = tex.as_ref().map_or(&self.item_group, |t| &self.textures[t]);
            pass.set_bind_group(0, group, &[]);
            draw_mesh(pass, m);
        }
        pass.set_bind_group(0, &self.world_group, &[]);
    }

    /// Meshes the held and dropped items into `item_meshes`; returns their glint layer.
    fn upload_items(&mut self, draws: &[EntityDraw]) -> MeshData {
        self.resolve_items(draws);
        self.load_frames(draws);
        // Kept as `None` until a frame is drawn, so `load_frames` still reads the models then.
        let frames = self.frames.take();
        if !self.map_icons.is_empty() {
            self.load_texture(hand::ICONS_TEXTURE);
        }
        let mut items = entity::build_items(draws, &self.item_models, |p| self.light_at(p));
        entity::hanging::build(
            &mut items,
            draws,
            frames.as_ref().unwrap_or(&Default::default()),
            &self.item_models,
            &self.frame_compasses,
            &self.dials,
            &self.map_icons,
            |p| self.light_at(p),
        );
        self.frames = frames;
        self.item_meshes.clear();
        let layers = std::iter::once((None, items.atlas)).chain(
            items
                .sprites
                .into_iter()
                .map(|((_, path), m)| (Some(path), m)),
        );
        for (tex, mesh) in layers {
            if let Some(tex) = &tex {
                // A map not yet received has no texture and is not drawn.
                if tex.starts_with("map/") && !self.textures.contains_key(tex) {
                    continue;
                }
                self.load_texture(tex);
            }
            if let Some(m) = self.upload_mesh(mesh, [0.0; 3]) {
                self.item_meshes.push((tex, m));
            }
        }
        self.flash_mesh = self.upload_mesh(items.flash, [0.0; 3]);
        let mut glint = items.glint;
        let base = glint.vertices.len() as u32;
        glint.vertices.extend(items.glint_flat.vertices);
        glint
            .indices
            .extend(items.glint_flat.indices.iter().map(|i| i + base));
        glint
    }

    /// Reads the item frame models when a frame is first drawn.
    fn load_frames(&mut self, draws: &[EntityDraw]) {
        if self.frames.is_some() || !draws.iter().any(entity::hanging::is_frame) {
            return;
        }
        let frames = self.source.as_mut().map(|source| {
            let mut read = |p: &str| source.read(&format!("assets/minecraft/{p}"));
            entity::hanging::Frames::load(&mut read)
        });
        self.frames = Some(frames.unwrap_or_default());
    }

    /// `MapData.updateMapData` of S34: the `columns` by `rows` colour bytes at `(x, z)`, then
    /// `MapRenderer.updateTexture`.
    pub fn map_update(&mut self, id: i32, area: [usize; 4], data: &[u8]) {
        let [x, z, columns, rows] = area;
        let colors = self.maps.entry(id).or_insert_with(|| vec![0; 128 * 128]);
        for i in 0..columns {
            for j in 0..rows {
                if let (Some(&c), Some(slot)) = (
                    data.get(i + j * columns),
                    colors.get_mut(x + i + (z + j) * 128),
                ) {
                    *slot = c;
                }
            }
        }
        let rgba = colors
            .iter()
            .flat_map(|&c| entity::hanging::map_pixel(c))
            .collect();
        let image = Image {
            width: 128,
            height: 128,
            rgba,
        };
        self.insert_texture(&format!("map/{id}"), &image);
    }

    /// Forgets every received map, as a new server's map ids start again.
    pub fn clear_maps(&mut self) {
        self.maps.clear();
        self.map_icons.clear();
        self.hand_groups.retain(|k, _| !k.starts_with("map/"));
        self.textures.retain(|k, _| !k.starts_with("map/"));
    }

    /// Hands over the received map colours, for the renderer that replaces this one.
    pub fn take_maps(&mut self) -> HashMap<i32, Vec<u8>> {
        std::mem::take(&mut self.maps)
    }

    /// Uploads maps taken from an earlier renderer.
    pub fn restore_maps(&mut self, maps: HashMap<i32, Vec<u8>>) {
        for (id, colors) in maps {
            self.map_update(id, [0, 0, 128, 128], &colors);
        }
    }

    /// Resolves the model of every held and dropped item that is new.
    pub(crate) fn resolve_items(&mut self, draws: &[EntityDraw]) {
        for key in draws
            .iter()
            .flat_map(|d| entity::wanted_items(d).chain(entity::hanging::wanted(d)))
        {
            let fresh = self
                .item_models
                .get(&key)
                .is_some_and(|m| m.as_ref().is_none_or(|m| !m.stale(&self.dials)));
            if fresh {
                continue;
            }
            let model = self.source.as_mut().and_then(|source| {
                let mut read = |p: &str| source.read(&format!("assets/minecraft/{p}"));
                entity::item::resolve(&mut read, &self.atlas, key.0, key.1, &self.dials)
            });
            self.item_models.insert(key, model);
        }
        for (key, turns) in draws
            .iter()
            .filter_map(|d| entity::hanging::compass(d, &self.dials))
        {
            if self.frame_compasses.contains_key(&key) {
                continue;
            }
            let model = self.source.as_mut().and_then(|source| {
                let mut read = |p: &str| source.read(&format!("assets/minecraft/{p}"));
                entity::item::resolve(&mut read, &self.atlas, key.0, key.1, &turns)
            });
            self.frame_compasses.insert(key, model);
        }
    }

    /// The name tags of the frame, in window pixels. The world pass draws them with no depth test and no depth
    /// write, so fire and later layers that pass the depth test cover them as in vanilla.
    pub fn set_tag_quads(&mut self, quads: Vec<Quad>) {
        self.tag_quads = quads;
    }

    pub fn set_on_fire(&mut self, on_fire: bool) {
        self.on_fire = on_fire;
    }

    /// Stores the decoded skin of player `key` and uploads its slot.
    pub fn set_player_skin(&mut self, key: u128, img: &Image) {
        let ([x, y], rgba) = self.entity_skins.set_player(key, img);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.entity_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(Skins::row_width() * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: Skins::row_width(),
                height: entity::SLOT,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Stores the decoded cape of player `key` and uploads its slot.
    pub fn set_player_cape(&mut self, key: u128, img: &Image) {
        let ([x, y], rgba) = self.entity_skins.set_cape(key, img);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.entity_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(Skins::row_width() * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: Skins::row_width(),
                height: entity::SLOT,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Whether the cape of player `key` is stored.
    pub fn has_player_cape(&self, key: u128) -> bool {
        self.entity_skins.cape(key).is_some()
    }

    /// Whether the skin of player `key` is stored; a replaced one has to be sent again.
    pub fn has_player_skin(&self, key: u128) -> bool {
        self.entity_skins.player(key).is_some()
    }

    /// The `SetVisibility` of the section `(cx, sy, cz)`, `None` while its chunk has no mesh (vanilla's `CompiledChunk.DUMMY`).
    pub fn section_visibility(&self, cx: i32, sy: i32, cz: i32) -> Option<u64> {
        self.meshes.get(&(cx, cz)).map(|m| m.vis[sy as usize])
    }

    /// Whether the section `(cx, sy, cz)` has a mesh that drew a block: vanilla's `CompiledChunk` that is not
    /// `DUMMY` and not `isEmpty()`, which `getDebugInfoRenders` counts.
    pub fn section_drawn(&self, cx: i32, sy: i32, cz: i32) -> bool {
        self.meshes
            .get(&(cx, cz))
            .is_some_and(|m| m.drawn >> sy & 1 == 1)
    }

    /// Outstanding mesh jobs: queued, running or waiting for upload.
    pub fn mesh_jobs(&self) -> usize {
        self.pending.len()
    }

    /// `Entity.getBrightnessForRender`: `[sky, block]` light (`0..=1`) in the block at `p`, 0 when its chunk is not loaded.
    pub fn light_at(&self, p: [f64; 3]) -> [f32; 2] {
        let [x, y, z] = p.map(|v| v.floor() as i32);
        self.meshes
            .get(&(x >> 4, z >> 4))
            .and_then(|m| m.light.as_ref())
            .map_or([0.0; 2], |l| {
                let (s, b) = l.get(x & 15, y.max(0), z & 15);
                [f32::from(s) / 15.0, f32::from(b) / 15.0]
            })
    }

    /// Draw one frame to the window: the world, then `overlay` in order. Offscreen renderers draw into their texture.
    pub fn render(&mut self, cam: &Camera, overlay: &[Quad]) {
        self.flush_meshes(cam);
        let Some(frame) = self.draw(cam, overlay) else {
            return;
        };
        if std::mem::take(&mut self.screenshot_requested) {
            self.screenshot = match (&frame, &self.target) {
                (Some(f), Target::Window { config, .. })
                    if config.usage.contains(wgpu::TextureUsages::COPY_SRC) =>
                {
                    Some(self.read_texture(&f.texture))
                }
                (None, Target::Offscreen { texture, .. }) => Some(self.read_texture(texture)),
                _ => None,
            };
        }
        match frame {
            Some(f) if self.split.is_some() => self.presenting = Some(f),
            Some(f) => f.present(),
            None => {}
        }
    }

    fn present_pending(&mut self) {
        if let Some(f) = self.presenting.take() {
            f.present();
        }
    }

    /// Presents the pending frame, then takes the next window image (`None` offscreen) and the
    /// view to draw into; `None` when the window image is lost.
    fn acquire(&mut self) -> Option<(Option<wgpu::SurfaceTexture>, wgpu::TextureView)> {
        self.present_pending();
        let frame = match &self.target {
            Target::Window { surface, .. } => match surface.get_current_texture() {
                Ok(f) => Some(f),
                Err(_) => {
                    self.resize(self.size().0, self.size().1);
                    return None;
                }
            },
            Target::Offscreen { .. } => None,
        };
        let view = match (&frame, &self.target) {
            (Some(f), _) => f.texture.create_view(&Default::default()),
            (None, Target::Offscreen { texture, .. }) => texture.create_view(&Default::default()),
            _ => return None,
        };
        Some((frame, view))
    }

    /// What the mods' render probes changed in the next frames: the hurt tint and the glint color.
    pub fn set_mod_look(&mut self, hurt: Option<[f32; 4]>, glint: Option<[f32; 4]>) {
        self.mod_look = mod_probe::Look { hurt, glint };
    }

    /// Time of day, weather and render distance for sky, fog and the light curve.
    pub fn set_environment(&mut self, environment: Environment) {
        let from = self.animated_to.replace(environment.ticks);
        // A tick counter that went backwards (new world) animates nothing; one frame never owes more than a second.
        let steps = from.map_or(0, |t| environment.ticks.saturating_sub(t).min(20));
        for _ in 0..steps {
            self.animate_atlas();
        }
        if self.environment.dimension.has_skylight() != environment.dimension.has_skylight() {
            self.dirty.extend(self.blocks.keys().copied());
        }
        self.environment = environment;
    }

    /// `TextureMap.updateAnimations`: one client tick; writes only the cells whose frame changed.
    fn animate_atlas(&mut self) {
        let (tile, pitch) = (self.atlas.tile, self.atlas.pitch());
        for (cell, rgba) in self.atlas_clock.tick(&self.animations) {
            let (cx, cy) = (cell % 16, cell / 16);
            for (level, rgba) in rgba.iter().take(self.mip_levels as usize + 1).enumerate() {
                let side = pitch >> level;
                let cell = padded(rgba, (tile >> level) as usize, PAD >> level);
                let write = |queue: &wgpu::Queue, texture| {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: level as u32,
                            origin: wgpu::Origin3d {
                                x: cx * side,
                                y: cy * side,
                                z: 0,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        &cell,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(side * 4),
                            rows_per_image: None,
                        },
                        wgpu::Extent3d {
                            width: side,
                            height: side,
                            depth_or_array_layers: 1,
                        },
                    );
                };
                write(&self.queue, &self.atlas_tex);
                for (queue, texture) in self.split.iter().flat_map(split::Split::atlases) {
                    write(queue, texture);
                }
            }
        }
    }

    /// `GameSettings.mipmapLevels` (0 to 4): rebuilds the block atlas texture with that many levels below the
    /// full size. The atlas caps it, so a flat atlas has none.
    pub fn set_mipmap_levels(&mut self, levels: u32) {
        let levels = levels.min(self.atlas.max_levels());
        if levels == self.mip_levels {
            return;
        }
        self.mip_levels = levels;
        for animation in &mut self.animations {
            animation.set_levels(self.atlas.tile as usize, levels);
        }
        self.atlas_tex = create_atlas_texture(&self.device, &self.queue, &self.atlas, levels);
        let view = self.atlas_tex.create_view(&Default::default());
        let flat = level_zero_view(&self.atlas_tex);
        let group =
            |globals, view| bind_group(&self.device, &self.layout_bg, globals, &self.sampler, view);
        self.world_group = group(&self.globals, &view);
        self.textures.insert(
            entity::gui::BLOCK_ATLAS.to_owned(),
            group(&self.globals, &flat),
        );
        self.item_group = group(&self.globals, &flat);
        self.hand_atlas_group = group(&self.hand_globals, &flat);
        if let Some(s) = &mut self.split {
            s.set_atlas(&self.atlas, levels);
        }
    }

    /// `PostChain.close`, then `GameRenderer.loadShader` when `name` (a jar path such as
    /// `shaders/post/notch.json`) is given: a loaded effect turns effects on, a failed one off.
    pub fn set_post(&mut self, name: Option<&str>) -> Result<(), String> {
        self.post = None;
        let Some(name) = name else { return Ok(()) };
        let format = self.color_format();
        let size = self.size();
        let post = match &mut self.source {
            Some(source) => {
                Post::load(&self.device, &self.queue, source, name, format, DEPTH, size)
            }
            None => Err("no client assets".to_owned()),
        };
        self.post_on = post.is_ok();
        self.post = Some(post?);
        Ok(())
    }

    /// F4, `GameRenderer.switchUseShader`: whether a loaded effect runs.
    pub fn toggle_post(&mut self) {
        self.post_on = !self.post_on;
    }

    /// First-person hand for the next frames; `None` hides it (F1, third person).
    /// `TextureManager.tick`: the needle positions of the compass and the clock, for the hand and
    /// for dropped items.
    pub fn set_dials(&mut self, dials: hand::DialTurns) {
        self.dials = dials;
    }

    pub fn set_hand(&mut self, hand: Option<Hand>) {
        self.hand = hand;
    }

    /// Particle quads for the next frame only, from [`crate::Particles::vertices`] with
    /// [`Renderer::atlas`] and the camera of that frame (the quads are relative to `Camera.pos`).
    pub fn set_particles(&mut self, quads: Quads) {
        self.particles = quads;
    }

    /// The block atlas that [`crate::Particles::vertices`] samples.
    pub fn atlas(&self) -> &Atlas {
        &self.atlas
    }

    /// Registers (or replaces) a GUI texture that quads name by `name` in `Quad.tex`, such as a
    /// server icon. A PNG that does not decode shows the missing tile.
    pub fn register_texture(&mut self, name: &str, png: &[u8]) {
        let image = decode_png(png).unwrap_or_else(|| {
            eprintln!("ferrocraft-render: {name} is not a PNG");
            missing_tile()
        });
        self.register_image(name, &image);
    }

    pub fn register_image(&mut self, name: &str, image: &Image) {
        let view = upload_texture(
            &self.device,
            &self.queue,
            image.width as u32,
            image.height as u32,
            &image.rgba,
        );
        let group = bind_group(
            &self.device,
            &self.layout_bg,
            &self.globals,
            &self.sampler,
            &view,
        );
        self.textures.insert(name.to_owned(), group);
    }

    /// Highest block that stops rain in a loaded column, as `World.getPrecipitationHeight`, and the column's biome id.
    fn rain_top(&self, x: i32, z: i32) -> Option<(i32, u8)> {
        let blocks = self.blocks.get(&(x >> 4, z >> 4))?;
        let ground =
            precipitation_height(blocks, x.rem_euclid(16) as usize, z.rem_euclid(16) as usize);
        Some((ground, self.biome_at(x, z)?))
    }

    /// Biome id of a loaded column.
    fn biome_at(&self, x: i32, z: i32) -> Option<u8> {
        let biomes = self.biomes.get(&(x >> 4, z >> 4))?;
        Some(biomes[(z.rem_euclid(16) as usize) << 4 | x.rem_euclid(16) as usize])
    }

    /// `World.getSkyColor` reads the temperature at the camera entity's block; plains when unloaded.
    fn sky_temperature(&self, cam: &Camera) -> f32 {
        let eye = cam.eye();
        let [x, y, z] = [eye[0], eye[1] - EYE_HEIGHT, eye[2]].map(|c| c.floor() as i32);
        self.biome_at(x, z)
            .map_or(PLAINS_TEMPERATURE, |b| temperature(b, x, y, z))
    }

    /// Replaces the decorations of map `id` (`S34PacketMaps.setMapdataTo`).
    pub fn map_icons(&mut self, id: i32, icons: &[(u8, i8, i8, u8)]) {
        let icons = icons
            .iter()
            .map(|&(kind, x, z, rotation)| hand::MapIcon {
                kind,
                x,
                z,
                rotation,
            })
            .collect();
        self.map_icons.insert(id, icons);
    }

    /// The parts of a held filled map: both arms, background, colours and decorations.
    fn map_draws(&mut self, hand: &Hand, damage: i16) -> Option<Vec<(hand::Draw, HandTex)>> {
        let (_, height) = self.hand_skin.as_ref()?;
        let height = *height;
        self.load_texture(hand::ICONS_TEXTURE);
        self.load_texture(hand::BACKGROUND_TEXTURE);
        let colors = self.hand_groups.contains_key(&format!("map/{damage}"));
        let icons = self
            .map_icons
            .get(&i32::from(damage))
            .map_or(&[][..], |v| v);
        let parts = hand::map_parts(hand, height, colors, icons);
        Some(
            parts
                .into_iter()
                .map(|(d, t)| (d, HandTex::Map(t)))
                .collect(),
        )
    }

    /// Hand geometry for this frame and the texture each part samples; empty when no hand or texture exists.
    fn hand_draw(&mut self) -> Vec<(hand::Draw, HandTex)> {
        let Some(hand) = self.hand else {
            return Vec::new();
        };
        let Some(kind) = hand.held else {
            let Some((_, height)) = self.hand_skin.as_ref() else {
                return Vec::new();
            };
            return vec![(hand::arm(&hand, *height), HandTex::Skin)];
        };
        if let HeldKind::Item {
            id: 358, damage, ..
        } = kind
        {
            return self.map_draws(&hand, damage).unwrap_or_default();
        }
        self.refresh_held(kind);
        match self.held.as_ref().map(|h| &h.1) {
            Some(Held::Block(mesh, display)) => {
                vec![(hand::block(&hand, mesh, *display), HandTex::Atlas)]
            }
            Some(Held::Flat(flat, _, _)) => vec![(hand::flat(&hand, flat), HandTex::Item)],
            Some(Held::BuiltIn(mesh, display, _)) => {
                vec![(hand::built_in(&hand, mesh, *display), HandTex::BuiltIn)]
            }
            _ => Vec::new(),
        }
    }

    /// Resolves the held model when `kind` changed and advances an animated sprite.
    fn refresh_held(&mut self, kind: HeldKind) {
        if self.held.as_ref().map(|h| h.0) != Some(kind) {
            let held = self.resolve_held(kind);
            self.held = Some((kind, held));
        }
        if let Some((_, Held::Flat(flat, _, strip))) = &mut self.held {
            let frame = self.dials.frame(strip.id, hand::strip_frames(&strip.image));
            if frame != flat.frame {
                **flat = hand::Flat::new(&strip.image, strip.display, frame);
            }
        }
    }

    fn resolve_held(&mut self, kind: HeldKind) -> Held {
        let (state, id, damage) = match kind {
            HeldKind::Block(state) => (state, (state >> 4) as i16, (state & 15) as i16),
            HeldKind::Item { id, damage, dye } => {
                if let Some(flat) = self.flat_item(id, damage, dye) {
                    return flat;
                }
                if let Some(held) = self.builtin_item(id, damage) {
                    return held;
                }
                if !(1..256).contains(&id) {
                    return Held::Nothing;
                }
                (((id as u16) << 4) | (damage as u16 & 15), id, damage)
            }
        };
        let display = world::inventory::items::model(id, damage)
            .zip(self.source.as_mut())
            .map_or(hand::ident(), |(name, source)| {
                hand::block_display(&mut |p| source.read(&format!("assets/minecraft/{p}")), name)
            });
        Held::Block(hand::held_mesh(state, &self.atlas, false), display)
    }

    fn banner_item_image(&mut self, banner: &crate::Banner) -> Option<Image> {
        let source = self.source.as_mut()?;
        crate::blockent::banner_image(
            &mut |name| {
                let bytes = source.read(&format!("assets/minecraft/textures/entity/{name}.png"))?;
                decode_png(&bytes)
            },
            banner,
        )
    }

    fn builtin_item(&mut self, id: i16, damage: i16) -> Option<Held> {
        let (crate::blockent::Tex::Named(tex), mesh) =
            crate::blockent::held_block_entity(id, damage, &self.entity_skins)?
        else {
            return None;
        };
        let name = world::inventory::items::model(id, damage)?;
        let source = self.source.as_mut()?;
        let display =
            hand::block_display(&mut |p| source.read(&format!("assets/minecraft/{p}")), name);
        let image = if id == 425 {
            self.banner_item_image(&crate::Banner {
                base: (damage & 15) as u8,
                layers: Vec::new(),
            })?
        } else {
            decode_png(&source.read(&format!("assets/minecraft/{tex}"))?)?
        };
        Some(Held::BuiltIn(mesh, display, self.hand_texture(&image)))
    }

    /// Meshes of the footprint quads and of each item's icon quads, with their textures uploaded.
    fn textured_particles(
        &mut self,
        footprint: Vec<Vertex>,
        items: Vec<((i16, i16), Vec<Vertex>)>,
        offset: [f32; 3],
    ) -> Vec<(String, GpuMesh)> {
        let mut out = Vec::new();
        let mut layers = vec![(Some(FOOTPRINT_SHEET.to_string()), footprint)];
        for ((id, damage), quads) in items {
            layers.push((self.item_texture(id, damage), quads));
        }
        for (tex, quads) in layers {
            let Some(tex) = tex else { continue };
            if let Some(m) = self.upload_mesh(quad_mesh(quads), offset) {
                self.load_texture(&tex);
                out.push((tex, m));
            }
        }
        out
    }

    /// The `layer0` texture path of a flat item model, cached.
    fn item_texture(&mut self, id: i16, damage: i16) -> Option<String> {
        if let Some(t) = self.item_textures.get(&(id, damage)) {
            return t.clone();
        }
        let name = world::inventory::items::model(id, damage);
        let source = self.source.as_mut();
        let found = name.zip(source).and_then(|(name, source)| {
            let mut read = |p: &str| source.read(&format!("assets/minecraft/{p}"));
            hand::flat_model(&mut read, name).and_then(|m| m.0.into_iter().next())
        });
        self.item_textures.insert((id, damage), found.clone());
        found
    }

    /// The extruded sprite of a `builtin/generated` item model: every `layerN` texture tinted by
    /// `ItemColors` (`dye` is the leather `display.color`) and drawn over the previous one.
    fn flat_item(&mut self, id: i16, damage: i16, dye: Option<i32>) -> Option<Held> {
        let name = world::inventory::items::model(id, damage)?;
        let source = self.source.as_mut()?;
        let mut read = |p: &str| source.read(&format!("assets/minecraft/{p}"));
        let (textures, display) = hand::flat_model(&mut read, name)?;
        let layers: Vec<_> = textures
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let tint = world::inventory::items::tint(id, damage, dye, i);
                Some((decode_png(&read(t)?)?, tint))
            })
            .collect();
        let image = hand::composite(&layers)?;
        let group = self.hand_texture(&image);
        let flat = Box::new(hand::Flat::new(
            &image,
            display,
            self.dials.frame(id, hand::strip_frames(&image)),
        ));
        Some(Held::Flat(flat, group, Strip { id, image, display }))
    }

    fn hand_texture(&self, image: &Image) -> wgpu::BindGroup {
        let view = upload_texture(
            &self.device,
            &self.queue,
            image.width as u32,
            image.height as u32,
            &image.rgba,
        );
        bind_group(
            &self.device,
            &self.layout_bg,
            &self.hand_globals,
            &self.sampler,
            &view,
        )
    }

    fn hand_group(&self, tex: HandTex) -> &wgpu::BindGroup {
        match (tex, &self.hand_skin, &self.held) {
            (HandTex::Skin | HandTex::Map(hand::MapTex::Skin), Some((group, _)), _) => self
                .hand
                .filter(|h| h.arm.slim)
                .and(self.hand_skin_slim.as_ref())
                .unwrap_or(group),
            (HandTex::Map(t), _, _) => self.map_group(t),
            (HandTex::Item, _, Some((_, Held::Flat(_, group, _)))) => group,
            (HandTex::BuiltIn, _, Some((_, Held::BuiltIn(_, _, group)))) => group,
            _ => &self.hand_atlas_group,
        }
    }

    /// Draws the cloud layer; fancy clouds draw twice: depth only, then color.
    fn draw_clouds<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, m: &'a GpuMesh, fancy: bool) {
        pass.set_bind_group(0, &self.cloud_group, &[]);
        let pipes = [&self.cloud_depth_pipe, &self.cloud_pipe];
        for pipe in &pipes[usize::from(!fancy)..] {
            pass.set_pipeline(pipe);
            draw_mesh(pass, m);
        }
    }

    /// Draws each precipitation mesh that has a texture.
    fn draw_precipitation<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        layers: [(&'a Option<GpuMesh>, &'a Option<wgpu::BindGroup>); 2],
    ) {
        for (mesh, group) in layers {
            if let (Some(m), Some(group)) = (mesh, group) {
                pass.set_bind_group(0, group, &[]);
                pass.set_pipeline(&self.water_pipe);
                draw_mesh(pass, m);
            }
        }
    }

    /// Rain and snow meshes for this frame.
    fn rain_mesh(&self, env: &Environment, cam: &Camera) -> (Option<GpuMesh>, Option<GpuMesh>) {
        let eye = cam.eye();
        let feet = [eye[0], eye[1] - EYE_HEIGHT, eye[2]];
        let range = rain_radius(self.fancy_graphics);
        let (rain, snow) = build_precipitation(env, feet, |x, z| self.rain_top(x, z), range);
        (self.upload_geometry(&rain), self.upload_geometry(&snow))
    }

    /// The hand-bound group of a held map part, the atlas group while it is not loaded.
    fn map_group(&self, part: hand::MapTex) -> &wgpu::BindGroup {
        let key = match (part, self.hand.and_then(|h| h.held)) {
            (hand::MapTex::Background, _) => hand::BACKGROUND_TEXTURE.to_owned(),
            (hand::MapTex::Icons, _) => hand::ICONS_TEXTURE.to_owned(),
            (_, Some(HeldKind::Item { damage, .. })) => format!("map/{damage}"),
            _ => String::new(),
        };
        self.hand_groups.get(&key).unwrap_or(&self.hand_atlas_group)
    }

    /// Uploads every part of the hand with its texture.
    fn hand_mesh(
        &mut self,
        cam: &Camera,
        world: &Globals,
        sun_brightness: f32,
    ) -> Vec<(GpuMesh, HandTex, Option<GpuMesh>)> {
        self.hand_draw()
            .into_iter()
            .filter_map(|(draw, tex)| self.hand_part(cam, world, sun_brightness, draw, tex))
            .collect()
    }

    /// Uploads one part of the hand and its own projection.
    fn hand_part(
        &mut self,
        cam: &Camera,
        world: &Globals,
        sun_brightness: f32,
        mut draw: hand::Draw,
        tex: HandTex,
    ) -> Option<(GpuMesh, HandTex, Option<GpuMesh>)> {
        let glint = !matches!(tex, HandTex::BuiltIn)
            && self.hand.is_some_and(|h| h.glint && h.held.is_some());
        if glint {
            self.load_texture(entity::GLINT_TEXTURE);
        }
        let age = self.environment.ticks as f32 + self.environment.partial;
        // `renderEffect` draws two passes; a flat item's sprite uv covers 16 px of the atlas.
        let uv_scale = if matches!(tex, HandTex::Item) {
            entity::ITEM_UV_SCALE
        } else {
            1.0
        };
        let item_glint = self.mod_look.item_glint();
        let glint_vertices: Vec<Vertex> = if glint {
            (0..2)
                .flat_map(|pass| {
                    draw.vertices.iter().map(move |v| Vertex {
                        uv: entity::glint_uv_item(v.uv.map(|c| c * uv_scale), age * 50.0, pass),
                        color: item_glint,
                        light: [1.0; 2],
                        ..*v
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let n = draw.vertices.len() as u32;
        let glint_indices: Vec<u32> = if glint {
            let second = draw.indices.iter().map(|i| i + n);
            draw.indices.iter().copied().chain(second).collect()
        } else {
            Vec::new()
        };
        let eye = cam.eye().map(|p| p.floor() as i32);
        let light = self
            .meshes
            .get(&(eye[0] >> 4, eye[2] >> 4))
            .and_then(|m| m.light.as_ref())
            .map_or([1.0, 0.0], |l| {
                let (s, b) = l.get(eye[0] & 15, eye[1], eye[2] & 15);
                [s as f32 / 15.0, b as f32 / 15.0]
            });
        for v in &mut draw.vertices {
            v.light = light;
        }
        let [w, h, ..] = world.screen;
        let globals = Globals {
            view_proj: mul(
                projection(cam.hand_fov_deg, w / h, 1024.0),
                mul(
                    hurt_matrix(cam.hurt_roll),
                    mul(bob_matrix(cam.bob), draw.model),
                ),
            ),
            eye: [0.0, 0.0, 0.0, self.environment.gamma],
            fog_color: world.fog_color,
            fog: [1.0e6, 2.0e6, sun_brightness, 1.5],
            screen: world.screen,
            hurt: world.hurt,
            dim: world.dim,
        };
        self.queue
            .write_buffer(&self.hand_globals, 0, bytemuck::bytes_of(&globals));
        let glint = if glint {
            self.upload_geometry(&SkyGeometry {
                vertices: glint_vertices,
                indices: glint_indices,
            })
        } else {
            None
        };
        let geometry = SkyGeometry {
            vertices: draw.vertices,
            indices: draw.indices,
        };
        Some((self.upload_geometry(&geometry)?, tex, glint))
    }

    fn upload_geometry(&self, g: &SkyGeometry) -> Option<GpuMesh> {
        if g.indices.is_empty() {
            return None;
        }
        let buf = |contents: &[u8], usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents,
                    usage,
                })
        };
        Some(GpuMesh {
            vertices: buf(
                bytemuck::cast_slice(&g.vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            indices: buf(bytemuck::cast_slice(&g.indices), wgpu::BufferUsages::INDEX),
            count: g.indices.len() as u32,
        })
    }

    fn draw_fire_world<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, fire: &'a FireFrame) {
        pass.set_pipeline(&self.fire_pipe);
        for (i, mesh) in fire.meshes.iter().enumerate() {
            if let Some(mesh) = mesh {
                pass.set_bind_group(0, &self.textures[entity::fire::TEXTURES[i]], &[]);
                draw_mesh(pass, mesh);
            }
        }
    }

    fn draw_fire_overlay<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, fire: &'a FireFrame) {
        if let (Some(buf), Some(quads)) = (&fire.buf, &fire.overlay) {
            self.draw_gui(pass, buf, quads);
        }
    }

    /// Fire meshes, first-person overlay quads and their vertex buffer for this frame.
    fn prepare_fire(&mut self, cam: &Camera, w: u32, h: u32) -> FireFrame {
        if (self.on_fire || !self.fires.is_empty()) && self.fire_frames[0] == 0 {
            self.load_fire_textures();
        }
        let fires = entity::fire::build(
            &self.fires,
            cam.yaw,
            self.environment.ticks,
            self.fire_frames,
        )
        .map(|m| self.upload_mesh(m, [0.0; 3]));
        let overlay = self.on_fire.then(|| {
            entity::fire::overlay(
                w as f32,
                h as f32,
                self.environment.ticks,
                self.fire_frames[1],
            )
        });
        let buf = overlay.as_ref().map(|quads| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("first-person fire"),
                    contents: bytemuck::cast_slice(
                        &quads.iter().flat_map(quad_vertices).collect::<Vec<_>>(),
                    ),
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });
        FireFrame {
            meshes: fires,
            overlay,
            buf,
        }
    }

    /// Reads each fire texture's frame count (`height / width`) and uploads it.
    fn load_fire_textures(&mut self) {
        for (i, name) in entity::fire::TEXTURES.iter().enumerate() {
            let image = self
                .source
                .as_mut()
                .and_then(|s| s.read(&format!("assets/minecraft/{name}")))
                .and_then(|bytes| decode_png(&bytes));
            self.fire_frames[i] =
                image.map_or(1, |image| (image.height / image.width.max(1)).max(1) as u32);
            self.load_texture(name);
        }
    }

    /// Draws one frame and returns its window image (`None` offscreen); `None` when it was lost.
    fn draw(&mut self, cam: &Camera, overlay: &[Quad]) -> Option<Option<wgpu::SurfaceTexture>> {
        self.resort_water(cam.pos);
        let (w, h) = self.size();
        if let Some(s) = &mut self.split {
            s.resize(&self.device, (w, h));
        }
        let mut env = self.environment;
        env.fog_light = self.fog_light_now(cam, &env);
        self.advance_post(env.partial);
        let fire = self.prepare_fire(cam, w, h);
        let shadow = self.prepare_shadows(cam);
        let sky = env.sky_state(self.sky_temperature(cam), look_vector(cam));
        let mut globals = Self::globals(cam, &env, &sky, (w, h));
        let m = globals.view_proj;
        globals.hurt = self.mod_look.hurt_tint();
        self.queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        // `renderCloudsCheck`: the clouds use their own far plane, `farPlaneDistance * 4`.
        let cloud_far = (env.render_distance_chunks * 64) as f32;
        let cloud_globals = Globals {
            view_proj: view_proj_far(cam, w as f32 / h as f32, cloud_far),
            ..globals
        };
        self.queue
            .write_buffer(&self.cloud_globals, 0, bytemuck::bytes_of(&cloud_globals));
        self.axes.write(&self.queue, cam, (w, h));
        // `setupTerrain`'s frustum test: a section draws when its box meets the view frustum.
        let frustum = crate::cull::Frustum::new(cam, w as f32 / h as f32, 1024.0);
        let mut visible = self.visible_sections(cam, &frustum);
        let near = self.opaque_near(cam);
        self.occlusion_cull(cam, m, &near, &mut visible);
        let shown = |(cx, cz): (i32, i32), sy: usize| visible.contains(&(cx, sy as i32, cz));
        // The workers draw the opaque chunks while this thread builds the rest of the frame.
        if let Some(s) = &self.split {
            s.submit(
                bytemuck::bytes_of(&globals),
                &globals.view_proj,
                near.into_iter().filter(|d| !self.meshes[&d.0].main),
                shown,
            );
        }
        let Some((frame, view)) = self.acquire() else {
            // The workers' readbacks must be unmapped before the next frame maps them again.
            if let Some(s) = &self.split {
                self.prev_depth = s.collect(&self.device, &self.queue, m);
            }
            return None;
        };
        let view = &view;
        let mut next_prev = None;

        let layers = build_sky(&env, &sky, cam.eye());
        let sky_solid = self.upload_geometry(&layers.solid);
        let sky_blend = self.upload_geometry(&layers.blend);
        let sky_add = self.upload_geometry(&layers.additive);
        let sky_dark = self.upload_geometry(&layers.dark);
        let end_sky = (env.dimension == Dimension::End)
            .then(|| self.upload_geometry(&build_end_sky(cam.pos)))
            .flatten();
        if end_sky.is_some() {
            self.load_texture(END_SKY_TEXTURE);
        }
        let clouds = (env.dimension.is_natural() && self.env_tex.has_clouds && env.fluid.is_none())
            .then(|| build_clouds(&env, &sky, cam.pos, &self.env_tex.clouds))
            .and_then(|g| self.upload_geometry(&g));

        let bolt_mesh = (!self.bolts.is_empty())
            .then(|| crate::lightning::build(&self.bolts, cam.pos))
            .and_then(|d| self.upload_mesh(d, cam.pos.map(|c| c as f32)));
        let border_mesh = self
            .border
            .map(|b| crate::border::quads(&b, cam.pos))
            .and_then(|v| self.upload_mesh(quad_mesh(v), cam.pos.map(|c| c as f32)));
        if border_mesh.is_some() {
            self.load_texture(crate::border::TEXTURE);
        }
        let (rain, snow) = self.rain_mesh(&env, cam);
        let hand = self.hand_mesh(cam, &globals, sky.sun_brightness);
        let offset = cam.pos.map(|c| c as f32);
        self.prepare_portals(cam);
        let crack_meshes = self.crack_meshes();
        let quads = std::mem::take(&mut self.particles);
        let particles_blend = self.upload_particle_layers(quads.blend, offset);
        let particles_solid = self.upload_particle_layers(quads.solid, offset);
        let curse = entity::guardian::build(&quads.curses, &self.entity_skins);
        let particle_curse = self.upload_mesh(curse, offset);

        overlay.iter().for_each(|q| self.load_texture(&q.tex));
        let verts: Vec<GuiVertex> = overlay.iter().flat_map(quad_vertices).collect();
        let gui_buf = (!verts.is_empty()).then(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::cast_slice(&verts),
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });

        let tag_quads = std::mem::take(&mut self.tag_quads);
        tag_quads.iter().for_each(|q| self.load_texture(&q.tex));
        let tag_buf = (!tag_quads.is_empty()).then(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("name tags"),
                    contents: bytemuck::cast_slice(
                        &tag_quads.iter().flat_map(quad_vertices).collect::<Vec<_>>(),
                    ),
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });

        let sel_buf = self.selection.map(|b| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::cast_slice(&selection_lines(b)),
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });

        let line_buf = (!self.lines.is_empty()).then(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::cast_slice(&self.lines),
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });

        let world = self.running_post().map_or(view, Post::main);
        let below_clouds = cam.pos[1] < 128.0;
        // Chunk positions are baked in world space as f32; chunks come from the camera's own area, so precision holds.
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: world,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: sky.fog[0] as f64 + CLEAR_COLOR[0],
                            g: sky.fog[1] as f64 + CLEAR_COLOR[1],
                            b: sky.fog[2] as f64 + CLEAR_COLOR[2],
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.env_group, &[]);
            // Vanilla order: fogged sky plane, glow, sun, moon, stars, then the fogged dark discs.
            pass.set_pipeline(&self.sky_fog_pipe);
            sky_solid.iter().for_each(|m| draw_mesh(&mut pass, m));
            pass.set_pipeline(&self.sky_pipe);
            sky_blend.iter().for_each(|m| draw_mesh(&mut pass, m));
            pass.set_pipeline(&self.sky_add_pipe);
            sky_add.iter().for_each(|m| draw_mesh(&mut pass, m));
            pass.set_pipeline(&self.sky_fog_pipe);
            sky_dark.iter().for_each(|m| draw_mesh(&mut pass, m));
            if let Some(m) = &end_sky {
                pass.set_bind_group(0, &self.textures[END_SKY_TEXTURE], &[]);
                pass.set_pipeline(&self.sky_pipe);
                draw_mesh(&mut pass, m);
                pass.set_bind_group(0, &self.env_group, &[]);
            }
            // `renderWorldPass`: below y 128 the clouds draw before the terrain, so near
            // geometry and particles are never covered by a cloud behind them.
            if let (Some(m), true) = (&clouds, below_clouds) {
                self.draw_clouds(&mut pass, m, env.clouds == 2);
            }
            pass.set_bind_group(0, &self.world_group, &[]);
            pass.set_pipeline(&self.opaque_pipe);
            // `renderInfos` holds the chunks in flood-fill order, near to far, so the depth test drops hidden fragments.
            if let Some(s) = &self.split {
                next_prev = s.collect(&self.device, &self.queue, m);
                s.draw(&mut pass);
                pass.set_bind_group(0, &self.world_group, &[]);
                pass.set_pipeline(&self.opaque_pipe);
            }
            for (k, g, sections) in self.opaque_near(cam) {
                if self.meshes[&k].main {
                    draw_sections(&mut pass, g, sections, |sy| shown(k, sy));
                }
            }
            let in_view = |(cx, cz): (i32, i32), y: [f64; 2]| {
                let (x, z) = (f64::from(cx) * 16.0, f64::from(cz) * 16.0);
                frustum.contains([x, y[0], z], [x + 16.0, y[1], z + 16.0])
            };
            if let Some(m) = &self.entity_mesh {
                pass.set_pipeline(&self.entity_pipe);
                pass.set_bind_group(0, &self.entity_group, &[]);
                draw_mesh(&mut pass, m);
                pass.set_pipeline(&self.opaque_pipe);
                pass.set_bind_group(0, &self.world_group, &[]);
            }
            for (m, p) in [
                (&self.ghost_mesh, &self.entity_ghost_pipe),
                (&self.gel_mesh, &self.entity_blend_pipe),
                (&self.eyes_mesh, &self.entity_add_pipe),
            ] {
                let Some(g) = m else { continue };
                pass.set_pipeline(p);
                pass.set_bind_group(0, &self.entity_group, &[]);
                draw_mesh(&mut pass, g);
                pass.set_bind_group(0, &self.world_group, &[]);
                pass.set_pipeline(&self.opaque_pipe);
            }
            if let Some(m) = &self.aura_mesh {
                pass.set_pipeline(&self.aura_pipe);
                pass.set_bind_group(0, &self.textures[entity::WITHER_ARMOR_TEXTURE], &[]);
                draw_mesh(&mut pass, m);
                pass.set_pipeline(&self.opaque_pipe);
                pass.set_bind_group(0, &self.world_group, &[]);
            }
            if let Some(m) = &self.charge_mesh {
                pass.set_pipeline(&self.aura_pipe);
                pass.set_bind_group(0, &self.textures[entity::CREEPER_ARMOR_TEXTURE], &[]);
                draw_mesh(&mut pass, m);
                pass.set_pipeline(&self.opaque_pipe);
                pass.set_bind_group(0, &self.world_group, &[]);
            }
            self.draw_items(&mut pass);
            self.draw_tiles(&mut pass);
            self.draw_beams(&mut pass);
            self.draw_portals(&mut pass);
            if let Some(m) = &self.glint_mesh {
                pass.set_pipeline(&self.hand_glint_pipe);
                pass.set_bind_group(0, &self.textures[entity::GLINT_TEXTURE], &[]);
                draw_mesh(&mut pass, m);
                pass.set_bind_group(0, &self.world_group, &[]);
                pass.set_pipeline(&self.opaque_pipe);
            }
            if let Some(m) = &self.flash_mesh {
                pass.set_bind_group(0, &self.env_group, &[]);
                pass.set_pipeline(&self.bolt_pipe);
                draw_mesh(&mut pass, m);
                pass.set_pipeline(&self.opaque_pipe);
                pass.set_bind_group(0, &self.world_group, &[]);
            }
            if let Some(buf) = &tag_buf {
                self.draw_gui(&mut pass, buf, &tag_quads);
                pass.set_bind_group(0, &self.world_group, &[]);
                pass.set_pipeline(&self.opaque_pipe);
            }
            if let Some(m) = &shadow {
                pass.set_pipeline(&self.shadow_pipe);
                pass.set_bind_group(0, &self.textures[entity::shadow::TEXTURE], &[]);
                draw_mesh(&mut pass, m);
            }
            self.draw_fire_world(&mut pass, &fire);
            if let Some(buf) = &sel_buf {
                pass.set_bind_group(0, &self.world_group, &[]);
                pass.set_pipeline(&self.selection_pipe);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..SELECTION_VERTICES, 0..1);
            }
            // `renderMiningProgress` follows the entities.
            pass.set_pipeline(&self.crack_pipe);
            for (tex, m) in &crack_meshes {
                pass.set_bind_group(0, &self.textures[tex.as_str()], &[]);
                draw_mesh(&mut pass, m);
            }
            pass.set_bind_group(0, &self.world_group, &[]);
            if let Some(m) = &bolt_mesh {
                pass.set_bind_group(0, &self.env_group, &[]);
                pass.set_pipeline(&self.bolt_pipe);
                draw_mesh(&mut pass, m);
                pass.set_pipeline(&self.opaque_pipe);
                pass.set_bind_group(0, &self.world_group, &[]);
            }
            // `EffectRenderer.renderParticles` runs after entities and before the translucent layer.
            // The particles added with alpha below 1 first, without depth writes; then those with alpha 1 that
            // write depth, so the water surface behind them does not paint over them.
            for (pipe, set) in [
                (&self.water_pipe, &particles_blend),
                (&self.entity_blend_pipe, &particles_solid),
            ] {
                pass.set_pipeline(pipe);
                draw_particles(&mut pass, &self.textures, &self.world_group, set);
            }
            if let Some(m) = &particle_curse {
                pass.set_pipeline(&self.entity_blend_pipe);
                pass.set_bind_group(0, &self.entity_group, &[]);
                draw_mesh(&mut pass, m);
                pass.set_bind_group(0, &self.world_group, &[]);
            }
            pass.set_pipeline(&self.translucent_pipe);
            // `RenderContainer.renderChunkLayer`: the translucent layer walks the chunks far to near.
            let mut water: Vec<_> = self
                .meshes
                .iter()
                .filter(|(&k, _)| in_view(k, [0.0, HEIGHT as f64]))
                .filter_map(|(k, m)| m.water.as_ref().map(|g| (chunk_distance(cam.pos, *k), g)))
                .collect();
            water.sort_by(|a, b| b.0.total_cmp(&a.0));
            water.into_iter().for_each(|(_, m)| draw_mesh(&mut pass, m));
            // `renderWorldBorder`: additive, no depth write, no culling, polygon offset (the `fs_crack` pipeline).
            if let Some(m) = &border_mesh {
                pass.set_pipeline(&self.border_pipe);
                pass.set_bind_group(0, &self.textures[crate::border::TEXTURE], &[]);
                draw_mesh(&mut pass, m);
                pass.set_bind_group(0, &self.world_group, &[]);
            }
            if let Some(buf) = &line_buf {
                pass.set_bind_group(0, &self.world_group, &[]);
                pass.set_pipeline(&self.line_pipe);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..self.lines.len() as u32, 0..1);
            }
            // `renderWorldPass`: at or above y 128 the clouds follow the translucent layer.
            if let (Some(m), false) = (&clouds, below_clouds) {
                self.draw_clouds(&mut pass, m, env.clouds == 2);
            }
            self.draw_precipitation(
                &mut pass,
                [(&rain, &self.rain_group), (&snow, &self.snow_group)],
            );
        }
        self.record_outlines(&mut enc);
        self.draw_hand_and_gui(
            &mut enc,
            [world, view],
            &hand,
            &fire,
            gui_buf.as_ref(),
            overlay,
        );
        self.prev_depth = next_prev;
        self.queue.submit([enc.finish()]);
        Some(frame)
    }

    fn globals(cam: &Camera, env: &Environment, sky: &SkyState, (w, h): (u32, u32)) -> Globals {
        Globals {
            view_proj: view_proj(cam, w as f32 / h as f32),
            eye: [
                cam.pos[0] as f32,
                cam.pos[1] as f32,
                cam.pos[2] as f32,
                env.gamma,
            ],
            fog_color: [sky.fog[0], sky.fog[1], sky.fog[2], 1.0],
            // Torch flicker is a slow random walk around 0 in vanilla, so the factor stays near 1.5.
            fog: match sky.fog_density {
                // A negative start tells `fs_world` to use `exp(-density * d)`.
                Some(d) => [-d, d, sky.sun_brightness, 1.5],
                None => [sky.fog_start, sky.fog_end, sky.sun_brightness, 1.5],
            },
            screen: [w as f32, h as f32, env.night_vision, env.sky_darkness],
            hurt: mod_probe::VANILLA_HURT,
            dim: [
                env.dimension.light_floor(),
                f32::from(env.dimension == Dimension::End),
                0.0,
                0.0,
            ],
        }
    }

    fn draw_hand_and_gui(
        &self,
        enc: &mut wgpu::CommandEncoder,
        // The world target (`minecraft:main` while an effect runs), then the window.
        [world, view]: [&wgpu::TextureView; 2],
        hand: &[(GpuMesh, HandTex, Option<GpuMesh>)],
        fire: &FireFrame,
        gui_buf: Option<&wgpu::Buffer>,
        overlay: &[Quad],
    ) {
        // Vanilla draws the hand on a cleared depth buffer, then the GUI.
        let mut pass = overlay_pass(enc, world, &self.depth);
        for part in hand {
            self.draw_hand(&mut pass, part);
        }
        self.draw_fire_overlay(&mut pass, fire);
        self.axes.draw(&mut pass);
        // `renderEntityOutlines` blends the outlines in before the effect.
        self.composite_outlines(&mut pass);
        // `updateCameraAndRender`: the effect runs after the hand and before the GUI.
        if let Some(post) = self.running_post() {
            drop(pass);
            post.process(&self.queue, enc);
            pass = overlay_pass(enc, view, &self.depth);
            post.blit(&mut pass);
        }
        if let Some(buf) = gui_buf {
            self.draw_gui(&mut pass, buf, overlay);
        }
    }

    fn draw_hand<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        (m, tex, glint): &'a (GpuMesh, HandTex, Option<GpuMesh>),
    ) {
        pass.set_bind_group(0, self.hand_group(*tex), &[]);
        pass.set_pipeline(&self.hand_pipe);
        draw_mesh(pass, m);
        if let (Some(g), Some(group)) = (glint, &self.hand_glint_group) {
            pass.set_bind_group(0, group, &[]);
            pass.set_pipeline(&self.hand_glint_pipe);
            draw_mesh(pass, g);
        }
    }

    /// The loaded effect while it runs (`useShader`).
    fn running_post(&self) -> Option<&Post> {
        self.post.as_ref().filter(|_| self.post_on)
    }

    /// The effect's `Time` step, once per frame while it runs.
    fn advance_post(&mut self, partial: f32) {
        if let (Some(post), true) = (&mut self.post, self.post_on) {
            post.advance(partial);
        }
    }

    fn draw_gui<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        buf: &'a wgpu::Buffer,
        overlay: &[Quad],
    ) {
        pass.set_vertex_buffer(0, buf.slice(..));
        // Consecutive quads with the same texture and blend share one draw; order is kept.
        let mut start = 0;
        for run in overlay.chunk_by(|a, b| a.tex == b.tex && a.blend == b.blend) {
            pass.set_bind_group(0, &self.textures[&*run[0].tex], &[]);
            pass.set_pipeline(&self.gui_pipes[run[0].blend as usize]);
            let end = start + run.len() as u32 * 6;
            pass.draw(start..end, 0..1);
            start = end;
        }
    }

    /// Render one frame offscreen and return `(width, height, rgba8)`. Only valid for offscreen renderers.
    pub fn render_to_rgba(&mut self, cam: &Camera, overlay: &[Quad]) -> (u32, u32, Vec<u8>) {
        self.render(cam, overlay);
        let Target::Offscreen { texture, .. } = &self.target else {
            panic!("render_to_rgba needs an offscreen renderer")
        };
        self.read_texture(texture)
    }

    /// Copies a rendered texture back as `(width, height, rgba8)`, swapping BGRA surfaces to RGBA.
    fn read_texture(&self, texture: &wgpu::Texture) -> (u32, u32, Vec<u8>) {
        let (w, h) = (texture.width(), texture.height());
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map readback"));
        self.device.poll(wgpu::Maintain::Wait);
        let mapped = slice.get_mapped_range();
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            out.extend_from_slice(&mapped[y * row as usize..y * row as usize + (w * 4) as usize]);
        }
        if matches!(
            texture.format(),
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for px in out.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
        (w, h, out)
    }
}

fn argb(c: u32) -> [f32; 4] {
    let ch = |s: u32| ((c >> s) & 255) as f32 / 255.0;
    [ch(16), ch(8), ch(0), ch(24)]
}

/// Two triangles over the corners top-left, top-right, bottom-right, bottom-left.
fn quad_vertices(q: &Quad) -> [GuiVertex; 6] {
    let v = |i: usize| GuiVertex {
        pos: q.pos[i],
        uv: q.uv[i],
        color: argb(q.color[i]),
    };
    [v(0), v(3), v(2), v(0), v(2), v(1)]
}

fn gui_pipelines(
    device: &wgpu::Device,
    layout_bg: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> [wgpu::RenderPipeline; 4] {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(include_str!("gui.wgsl").into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[layout_bg],
        push_constant_ranges: &[],
    });
    let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
    use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation::Add};
    let comp = |src, dst| C {
        src_factor: src,
        dst_factor: dst,
        operation: Add,
    };
    let alpha = comp(F::One, F::OneMinusSrcAlpha);
    [
        wgpu::BlendState {
            color: comp(F::SrcAlpha, F::OneMinusSrcAlpha),
            alpha,
        },
        wgpu::BlendState {
            color: comp(F::OneMinusDst, F::OneMinusSrc),
            alpha,
        },
        wgpu::BlendState {
            color: comp(F::Zero, F::OneMinusSrc),
            alpha,
        },
        wgpu::BlendState {
            color: comp(F::Src, F::One),
            alpha,
        },
    ]
    .map(|blend| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_gui"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GuiVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_gui"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        })
    })
}

/// Whether the pipeline draws with `glPolygonOffset(-3, -3)`: the crack overlay, and the flash of
/// primed TNT (`fs_sky`, depth tested, no depth write).
fn polygon_offset(fs: &str, depth: bool, depth_write: bool) -> bool {
    fs == "fs_crack" || (fs == "fs_sky" && depth && !depth_write)
}

fn build_pipelines(
    device: &wgpu::Device,
    layout_bg: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> [wgpu::RenderPipeline; 27] {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[layout_bg],
        push_constant_ranges: &[],
    });
    let world_attrs = WORLD_ATTRS;
    let alpha = Some(wgpu::BlendState::ALPHA_BLENDING);
    // Vanilla draws the sun and moon with `SRC_ALPHA, ONE`.
    let additive = Some(wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    });
    // `LayerArmorBase.renderGlint` and `RenderItem.renderEffect`: `blendFunc(SRC_COLOR, ONE)`.
    let glint_blend = Some(wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Src,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    });
    let pipe = |vs: &str,
                fs: &str,
                stride: usize,
                attrs: &[wgpu::VertexAttribute],
                blend: Option<wgpu::BlendState>,
                depth_write: bool,
                depth: bool,
                cull: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: stride as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: attrs,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    // `fs_cloud` writing depth is the depth-only first pass of fancy clouds.
                    write_mask: if fs == "fs_cloud" && depth_write {
                        wgpu::ColorWrites::empty()
                    } else {
                        wgpu::ColorWrites::ALL
                    },
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: if fs == "fs_flat" && vs == "vs_world" {
                    wgpu::PrimitiveTopology::LineList
                } else {
                    wgpu::PrimitiveTopology::TriangleList
                },
                cull_mode: cull.then_some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: depth_write,
                depth_compare: if fs == "fs_glint" {
                    // `depthFunc(GL_EQUAL)`: the glint lands only where the held item drew.
                    wgpu::CompareFunction::Equal
                } else if depth {
                    wgpu::CompareFunction::LessEqual
                } else {
                    wgpu::CompareFunction::Always
                },
                stencil: Default::default(),
                bias: if polygon_offset(fs, depth, depth_write) {
                    wgpu::DepthBiasState {
                        constant: -3,
                        slope_scale: -3.0,
                        clamp: 0.0,
                    }
                } else {
                    Default::default()
                },
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        })
    };
    let stride = std::mem::size_of::<Vertex>();
    let opaque_pipe = pipe(
        "vs_world",
        "fs_world",
        stride,
        &world_attrs,
        None,
        true,
        true,
        true,
    );
    let entity_pipe = pipe(
        "vs_world",
        "fs_world",
        stride,
        &world_attrs,
        None,
        true,
        true,
        false,
    );
    let water_pipe = pipe(
        "vs_world",
        "fs_world",
        stride,
        &world_attrs,
        alpha,
        false,
        true,
        false,
    );
    let translucent_pipe = pipe(
        "vs_world",
        "fs_world",
        stride,
        &world_attrs,
        alpha,
        false,
        true,
        true,
    );
    let sky_pipe = pipe(
        "vs_world",
        "fs_sky",
        stride,
        &world_attrs,
        alpha,
        false,
        false,
        false,
    );
    // `renderSky` runs under `setupFog(-1)`: the sky plane and the dark discs are fogged.
    let sky_fog_pipe = pipe(
        "vs_fog",
        "fs_sky_fog",
        stride,
        &world_attrs,
        alpha,
        false,
        false,
        false,
    );
    let sky_add_pipe = pipe(
        "vs_world",
        "fs_sky",
        stride,
        &world_attrs,
        additive,
        false,
        false,
        false,
    );
    // `RenderLightningBolt`: additive, depth tested, no lighting.
    let bolt_pipe = pipe(
        "vs_world",
        "fs_sky",
        stride,
        &world_attrs,
        additive,
        false,
        true,
        false,
    );
    let hand_glint_pipe = pipe(
        "vs_world",
        "fs_glint",
        stride,
        &world_attrs,
        glint_blend,
        false,
        true,
        false,
    );
    let cloud_pipe = pipe(
        "vs_fog",
        "fs_cloud",
        stride,
        &world_attrs,
        alpha,
        false,
        true,
        false,
    );
    let cloud_depth_pipe = pipe(
        "vs_fog",
        "fs_cloud",
        stride,
        &world_attrs,
        None,
        true,
        true,
        false,
    );
    // The hand draws opaque on a fresh depth buffer; its quads have no fixed winding.
    let hand_pipe = pipe(
        "vs_world",
        "fs_world",
        stride,
        &world_attrs,
        None,
        true,
        true,
        false,
    );
    let line_pipe = pipe(
        "vs_world",
        "fs_flat",
        stride,
        &world_attrs,
        alpha,
        false,
        true,
        false,
    );
    // `drawDebugAxes` clears the depth buffer first, so the axes ignore the hand's depth.
    let axes_pipe = pipe(
        "vs_world",
        "fs_flat",
        stride,
        &world_attrs,
        alpha,
        false,
        false,
        false,
    );
    let crack_pipe = pipe(
        "vs_world",
        "fs_crack",
        stride,
        &world_attrs,
        Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::Src,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::Zero,
                operation: wgpu::BlendOperation::Add,
            },
        }),
        false,
        true,
        true,
    );
    let fire_pipe = pipe(
        "vs_world",
        "fs_fire",
        stride,
        &world_attrs,
        None,
        true,
        true,
        false,
    );
    let shadow_pipe = pipe(
        "vs_world",
        "fs_shadow",
        stride,
        &world_attrs,
        alpha,
        false,
        true,
        false,
    );
    let border_pipe = pipe(
        "vs_world",
        "fs_crack",
        stride,
        &world_attrs,
        additive,
        false,
        true,
        false,
    );
    // `TileEntityBeaconRenderer`: unlit and unfogged; the inner beam is opaque, the outer one blended.
    let beam_pipe = pipe(
        "vs_world",
        "fs_beam",
        stride,
        &world_attrs,
        None,
        true,
        true,
        false,
    );
    let beam_glow_pipe = pipe(
        "vs_world",
        "fs_beam",
        stride,
        &world_attrs,
        alpha,
        false,
        true,
        false,
    );
    // `TileEntityEndPortalRenderer`: no light map, world fog, `blendFunc(SRC_ALPHA, ONE_MINUS_SRC_ALPHA)`
    // for layer 0 and `blendFunc(ONE, ONE)` for the rest; depth writes stay on and the layers share one plane.
    let portal_sky_pipe = pipe(
        "vs_world",
        "fs_portal",
        stride,
        &world_attrs,
        alpha,
        true,
        true,
        true,
    );
    let portal_add_pipe = pipe(
        "vs_world",
        "fs_portal",
        stride,
        &world_attrs,
        Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        }),
        true,
        true,
        true,
    );
    // `LayerCreeperCharge` and `LayerWitherAura` run additive with `depthMask(!invisible)`: only the
    // nearest face of the shell adds light.
    let aura_pipe = pipe(
        "vs_world",
        "fs_aura",
        stride,
        &world_attrs,
        Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        }),
        true,
        true,
        false,
    );
    // `drawSelectionBoundingBox`: `glLineWidth(2.0)`; wgpu lines are 1 px, so each edge is a
    // 2 px wide quad (`vs_thick`) with the same blend and depth test as the 1 px lines.
    let selection_pipe = pipe(
        "vs_thick",
        "fs_flat",
        stride,
        &world_attrs,
        alpha,
        false,
        true,
        false,
    );
    let entity_blend_pipe = pipe(
        "vs_world",
        "fs_world",
        stride,
        &world_attrs,
        alpha,
        true,
        true,
        false,
    );
    let entity_ghost_pipe = pipe(
        "vs_world",
        "fs_world",
        stride,
        &world_attrs,
        alpha,
        false,
        true,
        false,
    );
    // `LayerEndermanEyes`: `blendFunc(ONE, ONE)`, depth mask on, lit by the eye-light vertices.
    let entity_add_pipe = pipe(
        "vs_world",
        "fs_world",
        stride,
        &world_attrs,
        Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        }),
        true,
        true,
        false,
    );
    [
        opaque_pipe,
        water_pipe,
        translucent_pipe,
        sky_pipe,
        sky_add_pipe,
        sky_fog_pipe,
        cloud_pipe,
        cloud_depth_pipe,
        hand_pipe,
        line_pipe,
        axes_pipe,
        crack_pipe,
        bolt_pipe,
        fire_pipe,
        shadow_pipe,
        hand_glint_pipe,
        border_pipe,
        beam_pipe,
        beam_glow_pipe,
        portal_sky_pipe,
        portal_add_pipe,
        aura_pipe,
        selection_pipe,
        entity_pipe,
        entity_blend_pipe,
        entity_ghost_pipe,
        entity_add_pipe,
    ]
}

/// The 12 edges of a world-space box `[x0, y0, z0, x1, y1, z1]` as `vs_thick` triangles: each
/// vertex holds its own end in `pos`, the far end in `uv` and `light.x`, and its side in `light.y`.
fn selection_lines(b: [f64; 6]) -> [Vertex; SELECTION_VERTICES as usize] {
    let corner = |i: usize| [0, 1, 2].map(|axis| b[axis + 3 * ((i >> axis) & 1)] as f32);
    let end = |at: [f32; 3], far: [f32; 3], side: f32| Vertex {
        pos: at,
        uv: [far[0], far[1]],
        color: SELECTION_COLOR,
        light: [far[2], side],
    };
    let mut v = Vec::with_capacity(SELECTION_VERTICES as usize);
    // Corner indices differ in exactly one bit along an edge.
    for a in 0..8usize {
        for axis in 0..3 {
            if a & (1 << axis) == 0 {
                let (p, q) = (corner(a), corner(a | 1 << axis));
                // The far end flips the direction, so a flipped sign keeps the same side.
                let quad = [(p, q, -1.0), (p, q, 1.0), (q, p, -1.0), (q, p, 1.0)];
                for i in [0, 1, 2, 0, 2, 3] {
                    let (at, far, side) = quad[i];
                    v.push(end(at, far, side));
                }
            }
        }
    }
    v.try_into().expect("12 edges of 6 vertices")
}

/// Indexed triangles for vertices that come four per quad.
fn quad_mesh(vertices: Vec<Vertex>) -> MeshData {
    let indices = (0..vertices.len() as u32 / 4)
        .flat_map(|q| [0, 1, 2, 0, 2, 3].map(|i| q * 4 + i))
        .collect();
    MeshData { vertices, indices }
}

mod axes;
mod block_entities;
mod outline;
mod particle_draw;
use particle_draw::draw_particles;
mod shadow;
mod split;
pub use split::limit_raster_threads;

/// The camera in the coordinates of the chunk at `origin`.
fn chunk_relative(cam: [f64; 3], origin: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| (cam[i] - f64::from(origin[i])) as f32)
}

/// Squared horizontal distance from the camera to the centre of chunk `key`.
fn chunk_distance(cam: [f64; 3], key: (i32, i32)) -> f64 {
    let (dx, dz) = (
        f64::from(key.0 * 16 + 8) - cam[0],
        f64::from(key.1 * 16 + 8) - cam[2],
    );
    dx * dx + dz * dz
}

fn draw_mesh<'a>(pass: &mut wgpu::RenderPass<'a>, m: &'a GpuMesh) {
    pass.set_vertex_buffer(0, m.vertices.slice(..));
    pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
    pass.draw_indexed(0..m.count, 0, 0..1);
}

/// Draws the sections of `m` that `shown` keeps, merging adjacent ones into one call.
fn draw_sections(
    pass: &mut wgpu::RenderPass<'_>,
    m: &GpuMesh,
    sections: &[u32; 17],
    shown: impl Fn(usize) -> bool,
) {
    pass.set_vertex_buffer(0, m.vertices.slice(..));
    pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
    let mut sy = 0;
    while sy < 16 {
        if !shown(sy) {
            sy += 1;
            continue;
        }
        let start = sy;
        while sy < 16 && shown(sy) {
            sy += 1;
        }
        if sections[sy] > sections[start] {
            pass.draw_indexed(sections[start]..sections[sy], 0, 0..1);
        }
    }
}

async fn request_device(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> (wgpu::Adapter, wgpu::Device, wgpu::Queue) {
    let mut adapter = None;
    // A software adapter (lavapipe, WARP) is the fallback when no GPU exists, e.g. on CI runners.
    for force_fallback_adapter in [false, true] {
        adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: surface,
                force_fallback_adapter,
                ..Default::default()
            })
            .await;
        if adapter.is_some() {
            break;
        }
    }
    let adapter = adapter.expect("no wgpu adapter found");
    let limits = wgpu::Limits::default();
    let (device, queue) = adapter
        .request_device(
            &wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            },
            None,
        )
        .await
        .expect("request wgpu device");
    (adapter, device, queue)
}

/// The group of the world pipelines: globals, a texture and its sampler.
fn world_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            bgl_entry(
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            bgl_entry(
                1,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            bgl_entry(
                2,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ],
    })
}

fn atlas_sampler() -> wgpu::SamplerDescriptor<'static> {
    wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        // `GL_NEAREST_MIPMAP_LINEAR`: nearest texel in a level, a blend of two levels.
        mipmap_filter: wgpu::FilterMode::Linear,
        // GL_REPEAT: `options_background.png` tiles with texture coordinates past 1.
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        ..Default::default()
    }
}

fn bgl_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    }
}

fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    globals: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn target_size(t: &Target) -> (u32, u32) {
    match t {
        Target::Window { config, .. } => (config.width, config.height),
        Target::Offscreen { width, height, .. } => (*width, *height),
    }
}

fn offscreen_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OFFSCREEN,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// A pass that keeps the color of `view` and clears the depth buffer: the hand, then the GUI.
fn overlay_pass<'e>(
    enc: &'e mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
) -> wgpu::RenderPass<'e> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
    })
}

pub(crate) fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> wgpu::TextureView {
    create_texture(device, queue, w, h, rgba).create_view(&Default::default())
}

fn create_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> wgpu::Texture {
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        rgba,
    )
}

/// A view of the atlas that exposes level 0 only, for items (`setBlurMipmap(false, false)`).
fn level_zero_view(tex: &wgpu::Texture) -> wgpu::TextureView {
    tex.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: 0,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

/// The block atlas with levels 0 to `levels` of its mip chain.
fn create_atlas_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    atlas: &Atlas,
    levels: u32,
) -> wgpu::Texture {
    let mips = atlas.mips(levels);
    let data: Vec<u8> = std::iter::once(&atlas.rgba)
        .chain(&mips)
        .flatten()
        .copied()
        .collect();
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: atlas.width,
                height: atlas.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &data,
    )
}

/// `Entity.getLook`: the unit vector the camera faces.
fn look_vector(cam: &Camera) -> [f32; 3] {
    let (yaw, pitch) = (cam.yaw.to_radians(), cam.pitch.to_radians());
    [
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    ]
}

/// Column-major view-projection (OpenGL-style camera math, wgpu 0..1 depth).
pub fn view_proj(cam: &Camera, aspect: f32) -> [[f32; 4]; 4] {
    view_proj_far(cam, aspect, crate::occlude::FAR_PLANE)
}

/// [`view_proj`] with the far plane at `far`.
fn view_proj_far(cam: &Camera, aspect: f32, far: f32) -> [[f32; 4]; 4] {
    let yaw = cam.yaw.to_radians();
    let fwd = look_vector(cam);
    let right = [-yaw.cos(), 0.0, -yaw.sin()];
    let up = cross(right, fwd);
    let eye = [cam.pos[0] as f32, cam.pos[1] as f32, cam.pos[2] as f32];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let view = [
        [right[0], up[0], -fwd[0], 0.0],
        [right[1], up[1], -fwd[1], 0.0],
        [right[2], up[2], -fwd[2], 0.0],
        [-dot(right, eye), -dot(up, eye), dot(fwd, eye), 1.0],
    ];
    mul(
        projection(cam.fov_deg, aspect, far),
        mul(
            hurt_matrix(cam.hurt_roll),
            mul(bob_matrix(cam.bob), mul(nausea_matrix(cam.nausea), view)),
        ),
    )
}

/// `rotatef(roll, 0, 0, 1)` of `applyHurtCam`.
fn hurt_matrix(roll: f32) -> [[f32; 4]; 4] {
    let (s, c) = roll.to_radians().sin_cos();
    [
        [c, s, 0.0, 0.0],
        [-s, c, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// `rotatef(a, 0, 1, 1)`, `scalef(sx, 1, 1)`, `rotatef(-a, 0, 1, 1)` of the nausea wobble, column-major.
fn nausea_matrix([deg, sx]: [f32; 2]) -> [[f32; 4]; 4] {
    let (s, c) = deg.to_radians().sin_cos();
    let (y, z) = (
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    );
    let k = 1.0 - c;
    let rot = |s: f32| {
        [
            [c, z * s, -y * s, 0.0],
            [-z * s, y * y * k + c, y * z * k, 0.0],
            [y * s, y * z * k, z * z * k + c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    };
    let scale = [
        [sx, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    mul(rot(s), mul(scale, rot(-s)))
}

/// `T(x, y, 0) * Rz(roll) * Rx(pitch)` of `EntityRenderer.setupViewBobbing`, column-major.
fn bob_matrix([x, y, roll, pitch]: [f32; 4]) -> [[f32; 4]; 4] {
    let (sr, cr) = roll.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    let t = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [x, y, 0.0, 1.0],
    ];
    let rz = [
        [cr, sr, 0.0, 0.0],
        [-sr, cr, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let rx = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, cp, sp, 0.0],
        [0.0, -sp, cp, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    mul(t, mul(rz, rx))
}

fn present_mode(vsync: bool) -> wgpu::PresentMode {
    if vsync {
        wgpu::PresentMode::AutoVsync
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
}

fn projection(fov_deg: f32, aspect: f32, far: f32) -> [[f32; 4]; 4] {
    let near = crate::occlude::NEAR_PLANE;
    let f = 1.0 / (fov_deg.to_radians() / 2.0).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut o = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            o[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    o
}

/// Per-frame fire geometry: world billboards, first-person quads and their vertex buffer.
struct FireFrame {
    meshes: [Option<GpuMesh>; 2],
    overlay: Option<Vec<Quad>>,
    buf: Option<wgpu::Buffer>,
}

fn record_pot(pots: &mut HashMap<[i32; 3], u16>, pos: [i32; 3], state: u16) {
    if matches!(state >> 4, 140 | 255) {
        pots.insert(pos, state);
    } else {
        pots.remove(&pos);
    }
}

/// Writes the recorded pot contents of chunk `key` into `data`; an entry whose block is no longer a pot is dropped.
fn overlay_pots(pots: &mut HashMap<[i32; 3], u16>, key: (i32, i32), data: &mut [u16]) {
    pots.retain(|p, state| {
        if (p[0].div_euclid(16), p[2].div_euclid(16)) != key {
            return true;
        }
        let i = index(
            p[0].rem_euclid(16) as usize,
            p[1] as usize,
            p[2].rem_euclid(16) as usize,
        );
        let is_pot = data[i] >> 4 == 140;
        if is_pot {
            data[i] = *state;
        }
        is_pot
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pot_contents_recorded_before_upload_overlay_the_empty_pot() {
        let mut pots = HashMap::new();
        let rose = (140 << 4) | 1;
        record_pot(&mut pots, [-8, 64, 6], rose);
        record_pot(&mut pots, [20, 64, 6], rose);
        let mut data = vec![0u16; 16 * 16 * HEIGHT];
        let at = index(8, 64, 6);
        data[at] = 140 << 4;
        overlay_pots(&mut pots, (-1, 0), &mut data);
        assert_eq!(data[at], rose);
        assert!(pots.contains_key(&[20, 64, 6]));
        data[at] = 1 << 4;
        overlay_pots(&mut pots, (-1, 0), &mut data);
        assert_eq!(data[at], 1 << 4);
        assert!(!pots.contains_key(&[-8, 64, 6]));
    }

    fn clip_x(cam: &Camera, p: [f32; 3]) -> f32 {
        let m = view_proj(cam, 1.0);
        (0..3).map(|c| m[c][0] * p[c]).sum::<f32>() + m[3][0]
    }

    /// A point at the player's left stays left while the pitch clamps at +-90.
    #[test]
    fn view_does_not_flip_at_the_pitch_clamp() {
        let at = |pitch| Camera {
            pos: [0.0; 3],
            yaw: 0.0,
            pitch,
            fov_deg: 70.0,
            ..Camera::default()
        };
        // Yaw 0 faces +z, so +x is on the left of the screen: clip x < 0.
        for pitch in [-90.0, -89.0, 0.0, 89.0, 90.0] {
            assert!(clip_x(&at(pitch), [1.0, 0.0, 0.0]) < 0.0, "pitch {pitch}");
        }
    }

    #[test]
    fn nausea_wobble_squashes_x_between_two_rotations_about_0_1_1() {
        let apply = |m: [[f32; 4]; 4], p: [f32; 3]| {
            [0, 1, 2].map(|r| (0..3).map(|c| m[c][r] * p[c]).sum::<f32>())
        };
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        let p = [1.0, 2.0, 3.0];
        assert!(near(apply(nausea_matrix([77.0, 1.0]), p), p), "no squash");
        assert!(near(apply(nausea_matrix([0.0, 2.0]), p), [2.0, 2.0, 3.0]));
        // The rotation axis has no x part, so the squash leaves it alone at any angle.
        assert!(near(
            apply(nausea_matrix([77.0, 2.0]), [0.0, 1.0, 1.0]),
            [0.0, 1.0, 1.0]
        ));
    }

    #[test]
    fn bob_translates_then_rolls_then_pitches_in_view_space() {
        let apply = |m: [[f32; 4]; 4], p: [f32; 3]| {
            [0, 1, 2].map(|r| (0..3).map(|c| m[c][r] * p[c]).sum::<f32>() + m[3][r])
        };
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        let p = [1.0, 2.0, 3.0];
        assert!(near(apply(bob_matrix([0.0; 4]), p), p));
        assert!(near(
            apply(bob_matrix([0.5, -0.25, 0.0, 0.0]), p),
            [1.5, 1.75, 3.0]
        ));
        assert!(near(
            apply(bob_matrix([0.0, 0.0, 90.0, 0.0]), [1.0, 0.0, 0.0]),
            [0.0, 1.0, 0.0]
        ));
        assert!(near(
            apply(bob_matrix([0.0, 0.0, 0.0, 90.0]), [0.0, 1.0, 0.0]),
            [0.0, 0.0, 1.0]
        ));
        assert!(near(
            apply(bob_matrix([1.0, 0.0, 90.0, 0.0]), [1.0, 0.0, 0.0]),
            [1.0, 1.0, 0.0]
        ));
    }
}
