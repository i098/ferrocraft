//! `BlockPart.Deserializer`, `BlockPartFace.Deserializer` and `BlockFaceUV.Deserializer` of 1.8.9:
//! a malformed field rejects the whole model, which then falls back to the missing model.
use super::FACE_NAMES;
use serde_json::Value;

pub(super) struct Face {
    pub uv: [f32; 4],
    pub turns: usize,
    pub tex: String,
    pub cull: Option<usize>,
    pub tint: bool,
}

pub(super) struct Element {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub rot: Option<([f32; 3], usize, f32, bool)>,
    pub shade: bool,
    pub faces: [Option<Face>; 6],
}

fn floats<const N: usize>(v: &Value) -> Option<[f32; N]> {
    let a = v.as_array().filter(|a| a.len() == N)?;
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64()? as f32;
    }
    Some(out)
}

/// `BlockPart.parsePositionTo`: three numbers, each within -16..=32.
fn position(v: &Value) -> Option<[f32; 3]> {
    floats::<3>(v).filter(|p| p.iter().all(|c| (-16.0..=32.0).contains(c)))
}

/// A JSON field that is optional but must have the right type when present.
fn opt<'a, T>(
    o: &'a Value,
    key: &str,
    get: impl Fn(&'a Value) -> Option<T>,
    default: T,
) -> Option<T> {
    o.get(key).map_or(Some(default), get)
}

fn face_index(name: &str) -> Option<usize> {
    FACE_NAMES.iter().position(|n| *n == name)
}

/// `BlockPart.func_178236_a`: the `uv` a face gets when the JSON gives none.
fn default_uv(face: usize, from: [f32; 3], to: [f32; 3]) -> [f32; 4] {
    match face {
        0 | 1 => [from[0], from[2], to[0], to[2]],
        2 | 3 => [from[0], 16.0 - to[1], to[0], 16.0 - from[1]],
        _ => [from[2], 16.0 - to[1], to[2], 16.0 - from[1]],
    }
}

fn parse_rotation(r: &Value) -> Option<([f32; 3], usize, f32, bool)> {
    let name = r.get("axis")?.as_str()?;
    let axis = ["x", "y", "z"].iter().position(|a| *a == name)?;
    let angle = r.get("angle")?.as_f64()? as f32;
    if ![0.0, 22.5, -22.5, 45.0, -45.0].contains(&angle) {
        return None;
    }
    let rescale = opt(r, "rescale", Value::as_bool, false)?;
    Some((floats(r.get("origin")?)?, axis, angle, rescale))
}

fn parse_face(f: &Value, i: usize, from: [f32; 3], to: [f32; 3]) -> Option<Face> {
    let uv = match f.get("uv") {
        None => default_uv(i, from, to),
        Some(v) => floats(v)?,
    };
    let turns = opt(f, "rotation", Value::as_i64, 0)?;
    if ![0, 90, 180, 270].contains(&turns) {
        return None;
    }
    let cull = opt(f, "cullface", Value::as_str, "")?;
    let tint = match f.get("tintindex") {
        None => false,
        Some(v) => v.as_i64().map(|_| true)?,
    };
    Some(Face {
        uv,
        turns: turns as usize / 90,
        tex: f.get("texture")?.as_str()?.to_owned(),
        cull: face_index(cull),
        tint,
    })
}

pub(super) fn parse_element(e: &Value) -> Option<Element> {
    let (from, to) = (position(e.get("from")?)?, position(e.get("to")?)?);
    let rot = match e.get("rotation") {
        None => None,
        Some(r) => Some(parse_rotation(r)?),
    };
    let shade = opt(e, "shade", Value::as_bool, true)?;
    let mut faces: [Option<Face>; 6] = Default::default();
    for (name, f) in e.get("faces")?.as_object()? {
        let i = face_index(name)?;
        faces[i] = Some(parse_face(f, i, from, to)?);
    }
    if faces.iter().all(Option::is_none) {
        return None;
    }
    Some(Element {
        from,
        to,
        rot,
        shade,
        faces,
    })
}

/// `ModelBakery.MODEL_MISSING`: the full cube, the missing texture on each face, culled on its own side.
pub(super) fn missing_element() -> Element {
    Element {
        from: [0.0; 3],
        to: [16.0; 3],
        rot: None,
        shade: true,
        faces: std::array::from_fn(|i| {
            Some(Face {
                uv: [0.0, 0.0, 16.0, 16.0],
                turns: 0,
                tex: "blocks/missingno".to_owned(),
                cull: Some(i),
                tint: false,
            })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_element;
    use serde_json::json;

    fn el(patch: serde_json::Value) -> serde_json::Value {
        let mut e = json!({"from":[0,0,0],"to":[16,16,16],"faces":{"up":{"texture":"#a"}}});
        for (k, v) in patch.as_object().unwrap() {
            e[k] = v.clone();
        }
        e
    }

    #[test]
    fn accepts_a_well_formed_element() {
        assert!(parse_element(&el(json!({}))).is_some());
        let rot = json!({"origin":[8,8,8],"axis":"y","angle":-22.5});
        assert!(parse_element(&el(json!({"rotation": rot}))).is_some());
    }

    #[test]
    fn rejects_malformed_fields() {
        for bad in [
            json!({"to":[9,16]}),
            json!({"to":[9,16,0,1]}),
            json!({"to":[9,16,33]}),
            json!({"from":[-17,0,0]}),
            json!({"to":[9,"x",0]}),
            json!({"shade":1}),
            json!({"faces":{}}),
            json!({"faces":{"top":{"texture":"#a"}}}),
            json!({"faces":{"up":{"texture":"#a","uv":[0,0,16]}}}),
            json!({"faces":{"up":{"texture":"#a","rotation":45}}}),
            json!({"faces":{"up":{"texture":"#a","cullface":3}}}),
            json!({"faces":{"up":{"texture":"#a","tintindex":"x"}}}),
            json!({"rotation":{"origin":[8,8,8],"axis":"y","angle":30}}),
            json!({"rotation":{"origin":[8,8],"axis":"y","angle":45}}),
            json!({"rotation":{"origin":[8,8,8],"axis":"w","angle":45}}),
            json!({"rotation":{"origin":[8,8,8],"axis":"y","angle":45,"rescale":"y"}}),
        ] {
            assert!(parse_element(&el(bad.clone())).is_none(), "{bad}");
        }
    }
}
