//! Worker threads that mesh chunks off the render thread, as vanilla 1.8.9 `ChunkRenderDispatcher`:
//! a fixed worker pool and a bounded number of outstanding tasks. The render thread uploads the results.

use crate::assets::Atlas;
use crate::mesh::{mesh, Meshes, Neighborhood};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// Mesh worker threads. Vanilla starts 2; meshing is pure CPU work, so one per core (less the render and server
/// threads) loads a large render distance many times faster with the same output.
fn workers() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(2).max(2))
}

/// Block data of one chunk, shared between the renderer and the jobs that read it.
pub type SharedBlocks = Arc<Vec<u16>>;

/// Biome ids of one chunk, index `z * 16 + x`.
pub type SharedBiomes = Arc<[u8; 256]>;

/// Server light of one chunk, `sky << 4 | block` per block (see `light::expand_server`).
pub type SharedLight = Arc<Vec<u8>>;

/// Light the server sent for `chunk`, or `None` when the chunk carries none.
pub fn server_light(chunk: &impl crate::ChunkBlocks, blocks: &[u16]) -> Option<SharedLight> {
    crate::light::expand_server(chunk, blocks).map(Arc::new)
}

/// A snapshot of the chunk and its eight neighbours, ordered as `Neighborhood::neighbors`.
pub struct Job {
    pub key: (i32, i32),
    /// Tells a result from the job that is still wanted for `key`.
    pub generation: u64,
    pub center: SharedBlocks,
    pub neighbors: [Option<SharedBlocks>; 8],
    pub has_skylight: bool,
    /// Biomes of the chunk and its neighbours, as `Neighborhood::biomes`.
    pub biomes: [Option<SharedBiomes>; 9],
    /// Server light of the chunk and its neighbours, as `Neighborhood::lights`.
    pub lights: [Option<SharedLight>; 9],
    /// Smooth lighting on (`GameSettings.ambientOcclusion != 0`).
    pub smooth: bool,
    /// Fancy graphics on (`GameSettings.fancyGraphics`).
    pub fancy: bool,
}

pub struct Done {
    pub key: (i32, i32),
    pub generation: u64,
    pub meshes: Meshes,
}

impl Job {
    /// Mesh on the calling thread.
    pub fn run(self, atlas: &Atlas) -> Done {
        let hood = Neighborhood {
            origin: self.key,
            center: &self.center,
            neighbors: std::array::from_fn(|i| self.neighbors[i].as_deref().map(Vec::as_slice)),
            biomes: std::array::from_fn(|i| self.biomes[i].as_deref()),
            lights: std::array::from_fn(|i| self.lights[i].as_deref().map(Vec::as_slice)),
        };
        Done {
            key: self.key,
            generation: self.generation,
            meshes: mesh(
                &hood,
                atlas,
                self.smooth,
                self.fancy,
                false,
                self.has_skylight,
            ),
        }
    }
}

pub struct Mesher {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    /// Worker thread count.
    pub workers: usize,
}

impl Mesher {
    pub fn new(atlas: Arc<Atlas>) -> Mesher {
        let (jobs, job_rx) = channel::<Job>();
        let (done_tx, done) = channel();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let workers = workers();
        for i in 0..workers {
            let (job_rx, done_tx, atlas) = (job_rx.clone(), done_tx.clone(), atlas.clone());
            std::thread::Builder::new()
                .name(format!("Chunk Batcher {i}"))
                .spawn(move || loop {
                    // The lock is released before meshing: only the wait for a job is serialized.
                    let Ok(job) = job_rx.lock().unwrap().recv() else {
                        return;
                    };
                    if done_tx.send(job.run(&atlas)).is_err() {
                        return;
                    }
                })
                .expect("spawn chunk mesh worker");
        }
        Mesher {
            jobs,
            done,
            workers,
        }
    }

    pub fn submit(&self, job: Job) {
        self.jobs.send(job).expect("chunk mesh workers exited");
    }

    pub fn try_recv(&self) -> Option<Done> {
        self.done.try_recv().ok()
    }

    pub fn recv(&self) -> Done {
        self.done.recv().expect("chunk mesh workers exited")
    }
}
