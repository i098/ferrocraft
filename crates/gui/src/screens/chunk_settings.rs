//! `ChunkProviderSettings.Factory`: the options of a Customized world and their JSON text.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Float,
    Int,
    Bool,
}

use Kind::{Bool, Float, Int};

/// The fields in `ChunkProviderSettings.Serializer` order: JSON name, kind, default.
/// The deserializer reads them in the same order.
const FIELDS: [(&str, Kind, f32); 78] = [
    ("coordinateScale", Float, 684.412),
    ("heightScale", Float, 684.412),
    ("lowerLimitScale", Float, 512.0),
    ("upperLimitScale", Float, 512.0),
    ("depthNoiseScaleX", Float, 200.0),
    ("depthNoiseScaleZ", Float, 200.0),
    ("depthNoiseScaleExponent", Float, 0.5),
    ("mainNoiseScaleX", Float, 80.0),
    ("mainNoiseScaleY", Float, 160.0),
    ("mainNoiseScaleZ", Float, 80.0),
    ("baseSize", Float, 8.5),
    ("stretchY", Float, 12.0),
    ("biomeDepthWeight", Float, 1.0),
    ("biomeDepthOffset", Float, 0.0),
    ("biomeScaleWeight", Float, 1.0),
    ("biomeScaleOffset", Float, 0.0),
    ("seaLevel", Int, 63.0),
    ("useCaves", Bool, 1.0),
    ("useDungeons", Bool, 1.0),
    ("dungeonChance", Int, 8.0),
    ("useStrongholds", Bool, 1.0),
    ("useVillages", Bool, 1.0),
    ("useMineShafts", Bool, 1.0),
    ("useTemples", Bool, 1.0),
    ("useMonuments", Bool, 1.0),
    ("useRavines", Bool, 1.0),
    ("useWaterLakes", Bool, 1.0),
    ("waterLakeChance", Int, 4.0),
    ("useLavaLakes", Bool, 1.0),
    ("lavaLakeChance", Int, 80.0),
    ("useLavaOceans", Bool, 0.0),
    ("fixedBiome", Int, -1.0),
    ("biomeSize", Int, 4.0),
    ("riverSize", Int, 4.0),
    ("dirtSize", Int, 33.0),
    ("dirtCount", Int, 10.0),
    ("dirtMinHeight", Int, 0.0),
    ("dirtMaxHeight", Int, 256.0),
    ("gravelSize", Int, 33.0),
    ("gravelCount", Int, 8.0),
    ("gravelMinHeight", Int, 0.0),
    ("gravelMaxHeight", Int, 256.0),
    ("graniteSize", Int, 33.0),
    ("graniteCount", Int, 10.0),
    ("graniteMinHeight", Int, 0.0),
    ("graniteMaxHeight", Int, 80.0),
    ("dioriteSize", Int, 33.0),
    ("dioriteCount", Int, 10.0),
    ("dioriteMinHeight", Int, 0.0),
    ("dioriteMaxHeight", Int, 80.0),
    ("andesiteSize", Int, 33.0),
    ("andesiteCount", Int, 10.0),
    ("andesiteMinHeight", Int, 0.0),
    ("andesiteMaxHeight", Int, 80.0),
    ("coalSize", Int, 17.0),
    ("coalCount", Int, 20.0),
    ("coalMinHeight", Int, 0.0),
    ("coalMaxHeight", Int, 128.0),
    ("ironSize", Int, 9.0),
    ("ironCount", Int, 20.0),
    ("ironMinHeight", Int, 0.0),
    ("ironMaxHeight", Int, 64.0),
    ("goldSize", Int, 9.0),
    ("goldCount", Int, 2.0),
    ("goldMinHeight", Int, 0.0),
    ("goldMaxHeight", Int, 32.0),
    ("redstoneSize", Int, 8.0),
    ("redstoneCount", Int, 8.0),
    ("redstoneMinHeight", Int, 0.0),
    ("redstoneMaxHeight", Int, 16.0),
    ("diamondSize", Int, 8.0),
    ("diamondCount", Int, 1.0),
    ("diamondMinHeight", Int, 0.0),
    ("diamondMaxHeight", Int, 16.0),
    ("lapisSize", Int, 7.0),
    ("lapisCount", Int, 1.0),
    ("lapisCenterHeight", Int, 16.0),
    ("lapisSpread", Int, 16.0),
];

/// `BiomeGenBase.hell.biomeID`: `fixedBiome` skips Hell and The End from here on.
pub const HELL: i32 = 8;

/// The index of the field with JSON name `name`.
pub fn field(name: &str) -> usize {
    FIELDS
        .iter()
        .position(|f| f.0 == name)
        .expect("field name exists")
}

pub fn kind(i: usize) -> Kind {
    FIELDS[i].1
}

/// `ChunkProviderSettings.Factory`; ints and booleans (0 or 1) are kept as `f32` too.
#[derive(Debug, Clone, PartialEq)]
pub struct Factory(pub [f32; 78]);

impl Default for Factory {
    fn default() -> Factory {
        Factory(FIELDS.map(|f| f.2))
    }
}

impl Factory {
    /// Stores `v` as the field's type stores it: an int field casts like `(int)f`.
    pub fn set(&mut self, i: usize, v: f32) {
        self.0[i] = match kind(i) {
            Int => v as i32 as f32,
            Float | Bool => v,
        };
    }

    /// `Factory.jsonToFactory`: defaults for empty or bad text. A field of the wrong type stops
    /// the read, and the fields after it keep their defaults, as the try block of
    /// `Serializer.deserialize` does.
    /// shortcut: serde_json is strict where Gson is lenient (unquoted keys and similar), and
    /// floats round through f64; use a lenient parser if players paste such text.
    pub fn parse(s: &str) -> Factory {
        let mut f = Factory::default();
        let Ok(Value::Object(o)) = serde_json::from_str::<Value>(s) else {
            return f;
        };
        for (i, &(name, kind, _)) in FIELDS.iter().enumerate() {
            if let Some(v) = o.get(name) {
                let Some(x) = read(v, kind) else { break };
                f.0[i] = x;
            }
            if name == "fixedBiome" {
                let b = f.0[i] as i32;
                f.0[i] = match b {
                    _ if !(-1..38).contains(&b) => -1.0,
                    _ if b >= HELL => (b + 2) as f32,
                    _ => b as f32,
                };
            }
        }
        f
    }

    /// `Factory.toString`: Gson's compact JSON.
    pub fn to_json(&self) -> String {
        let body: Vec<String> = FIELDS
            .iter()
            .zip(self.0)
            .map(|(&(name, kind, _), v)| {
                let v = match kind {
                    Float => java_float(v),
                    Int => (v as i32).to_string(),
                    Bool => (v != 0.0).to_string(),
                };
                format!("\"{name}\":{v}")
            })
            .collect();
        format!("{{{}}}", body.join(","))
    }
}

/// `JsonUtils.getFloat`, `getInt` and `getBoolean` on one value; `None` is the exception.
fn read(v: &Value, kind: Kind) -> Option<f32> {
    match (kind, v) {
        (Float, Value::Number(n)) => n.as_f64().map(|x| x as f32),
        // `LazilyParsedNumber.intValue`: an int, else a long cut to 32 bits, else the integer part.
        (Int, Value::Number(n)) => n
            .as_i64()
            .map(|x| x as i32)
            .or_else(|| n.as_f64().map(|x| x as i64 as i32))
            .map(|x| x as f32),
        // `JsonPrimitive.getAsBoolean`: `Boolean.parseBoolean` of the text for a non-boolean.
        (Bool, Value::Bool(b)) => Some(f32::from(u8::from(*b))),
        (Bool, Value::String(s)) => Some(f32::from(u8::from(s.eq_ignore_ascii_case("true")))),
        (Bool, Value::Number(_)) => Some(0.0),
        _ => None,
    }
}

/// `Float.toString`.
pub fn java_float(v: f32) -> String {
    let a = v.abs();
    if a == 0.0 || (1e-3..1e7).contains(&a) {
        let s = v.to_string();
        return if s.contains('.') || !v.is_finite() {
            s
        } else {
            s + ".0"
        };
    }
    let s = format!("{v:e}");
    let Some((m, e)) = s.split_once('e') else {
        return s;
    };
    let m = if m.contains('.') {
        m.to_owned()
    } else {
        format!("{m}.0")
    };
    format!("{m}E{e}")
}

/// `String.format("%.3f", (double) v)`: rounds the shortest decimal form of the double half up.
pub fn fixed3(v: f32) -> String {
    let s = format!("{:e}", f64::from(v));
    let Some((m, e)) = s.split_once('e') else {
        return s;
    };
    let neg = m.starts_with('-');
    let digits: String = m.chars().filter(char::is_ascii_digit).collect();
    let (Ok(n), Ok(exp)) = (digits.parse::<u128>(), e.parse::<i32>()) else {
        return s;
    };
    // `v = n * 10^p / 1000`.
    let p = exp - (digits.len() as i32 - 1) + 3;
    let thousandths = if p >= 0 {
        10u128.checked_pow(p as u32).and_then(|t| n.checked_mul(t))
    } else {
        10u128
            .checked_pow(p.unsigned_abs())
            .map(|q| n / q + u128::from(n % q * 2 >= q))
            .or(Some(0))
    };
    let Some(t) = thousandths else {
        return format!("{v:.3}");
    };
    let sign = if neg { "-" } else { "" };
    format!("{sign}{}.{:03}", t / 1000, t % 1000)
}

#[cfg(test)]
mod tests {
    use super::{field, fixed3, java_float, Factory};

    /// `new ChunkProviderSettings.Factory().toString()` of the 1.8.9 client.
    const VANILLA_DEFAULT: &str = r#"{"coordinateScale":684.412,"heightScale":684.412,"lowerLimitScale":512.0,"upperLimitScale":512.0,"depthNoiseScaleX":200.0,"depthNoiseScaleZ":200.0,"depthNoiseScaleExponent":0.5,"mainNoiseScaleX":80.0,"mainNoiseScaleY":160.0,"mainNoiseScaleZ":80.0,"baseSize":8.5,"stretchY":12.0,"biomeDepthWeight":1.0,"biomeDepthOffset":0.0,"biomeScaleWeight":1.0,"biomeScaleOffset":0.0,"seaLevel":63,"useCaves":true,"useDungeons":true,"dungeonChance":8,"useStrongholds":true,"useVillages":true,"useMineShafts":true,"useTemples":true,"useMonuments":true,"useRavines":true,"useWaterLakes":true,"waterLakeChance":4,"useLavaLakes":true,"lavaLakeChance":80,"useLavaOceans":false,"fixedBiome":-1,"biomeSize":4,"riverSize":4,"dirtSize":33,"dirtCount":10,"dirtMinHeight":0,"dirtMaxHeight":256,"gravelSize":33,"gravelCount":8,"gravelMinHeight":0,"gravelMaxHeight":256,"graniteSize":33,"graniteCount":10,"graniteMinHeight":0,"graniteMaxHeight":80,"dioriteSize":33,"dioriteCount":10,"dioriteMinHeight":0,"dioriteMaxHeight":80,"andesiteSize":33,"andesiteCount":10,"andesiteMinHeight":0,"andesiteMaxHeight":80,"coalSize":17,"coalCount":20,"coalMinHeight":0,"coalMaxHeight":128,"ironSize":9,"ironCount":20,"ironMinHeight":0,"ironMaxHeight":64,"goldSize":9,"goldCount":2,"goldMinHeight":0,"goldMaxHeight":32,"redstoneSize":8,"redstoneCount":8,"redstoneMinHeight":0,"redstoneMaxHeight":16,"diamondSize":8,"diamondCount":1,"diamondMinHeight":0,"diamondMaxHeight":16,"lapisSize":7,"lapisCount":1,"lapisCenterHeight":16,"lapisSpread":16}"#;

    #[test]
    fn default_json_matches_vanilla() {
        assert_eq!(Factory::default().to_json(), VANILLA_DEFAULT);
        assert_eq!(Factory::parse(VANILLA_DEFAULT), Factory::default());
    }

    /// Values that the 1.8.9 `Factory.jsonToFactory` gave for the same text.
    #[test]
    fn parse_matches_vanilla() {
        let f = Factory::parse(
            r#"{"fixedBiome":8,"seaLevel":8.7,"useCaves":"TRUE","useDungeons":1,"coordinateScale":0.0001,"heightScale":1e7}"#,
        );
        let json = f.to_json();
        assert!(json.starts_with(r#"{"coordinateScale":1.0E-4,"heightScale":1.0E7,"#));
        assert!(json.contains(r#""seaLevel":8,"useCaves":true,"useDungeons":false,"#));
        assert!(json.contains(r#""fixedBiome":10,"#));
        // A string for a float stops the read: later fields keep their defaults.
        let f = Factory::parse(r#"{"fixedBiome":7,"baseSize":"x","stretchY":3}"#);
        assert_eq!(f, Factory::default());
        assert_eq!(Factory::parse("{bad"), Factory::default());
        assert_eq!(Factory::parse("[1]"), Factory::default());
        let f = Factory::parse(r#"{"fixedBiome":38}"#);
        assert_eq!(f.0[field("fixedBiome")], -1.0);
    }

    #[test]
    fn number_text_matches_java() {
        // `String.format("%5.3f", ...)` of the 1.8.9 client: half up, not half even.
        assert_eq!(fixed3(1.0625), "1.063");
        assert_eq!(fixed3(0.0625), "0.063");
        assert_eq!(fixed3(1000.0625), "1000.063");
        assert_eq!(fixed3(684.412), "684.412");
        assert_eq!(fixed3(0.0), "0.000");
        assert_eq!(fixed3(0.0004), "0.000");
        assert_eq!(java_float(512.0), "512.0");
        assert_eq!(java_float(0.0), "0.0");
        assert_eq!(java_float(1.5e-5), "1.5E-5");
    }
}
