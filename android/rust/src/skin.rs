//! Cards and cases: the pictures out of cases, and what an opening looks,
//! sounds and feels like.
//!
//! The pictures are drawn by the crate the native client draws them with
//! (`native/crates/skin`), so an item looks here as it does there and in a
//! browser. [`draw`] makes one, as Android's `Bitmap.setPixels` takes it; it
//! is called from a thread that may take its time, and Kotlin keeps what
//! came out (`ui/cards/Skins.kt`). An opening is laid out by the native
//! client's `unbox.rs`, which is the web client's `unbox.ts`.
//!
//! All of it is asked with an item's three numbers and a seed in letters.
//! What is out of its range is no picture; nothing here reads more than
//! [`MAX_ASKED`] looks or draws larger than [`MAX_SIDE`].

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

// `unbox.rs` finds its pictures and odds under this name, as in `native/`.
pub use schatter_skin::*;

use crate::unbox;

/// The most looks answered about at once: a whole collection, as the core
/// holds one (`schatter_core::wire::MAX_ITEMS`).
pub const MAX_ASKED: usize = 1024;
/// A seed is a key or eight digits; a longer one is cut (`Look::card`).
const MAX_SEED: usize = 128;
/// Tiles to the left of where the strip starts, so that it starts full.
const LEAD: usize = 4;

/// A picture as Kotlin names it: the web client's `Item`, its tier by rank
/// and its heat in per mille.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Named {
    tier: u32,
    seed: String,
    heat: u32,
}

impl Named {
    fn look(self) -> Option<Look> {
        (self.tier <= MAX_TIER && self.heat <= MAX_HEAT).then(|| Look {
            tier: self.tier,
            seed: self.seed.chars().take(MAX_SEED).collect(),
            heat: self.heat,
        })
    }
}

impl From<&Look> for Named {
    fn from(look: &Look) -> Named {
        Named {
            tier: look.tier,
            seed: look.seed.clone(),
            heat: look.heat,
        }
    }
}

/// The picture of `(tier, seed, heat)`, `w` by `h` points and no more than
/// [`MAX_SIDE`]: a point as Android writes a colour, `0xaarrggbb`, not
/// premultiplied. (Not the bytes of a bitmap: their order is the
/// machine's.) With `foil` its foil lies at rest in it; `small` where it is
/// one among many. `None` for what is no picture.
pub fn draw(
    (tier, seed, heat): (i32, String, i32),
    (w, h): (i32, i32),
    foil: bool,
    small: bool,
) -> Option<Vec<i32>> {
    let look = Named {
        tier: tier.try_into().ok()?,
        seed,
        heat: heat.try_into().ok()?,
    }
    .look()?;
    let (w, h): (u32, u32) = (w.try_into().ok()?, h.try_into().ok()?);
    // Whoever asks makes a bitmap of that size: one that would come out
    // smaller is refused rather than cut.
    if w == 0 || h == 0 || w > MAX_SIDE.0 || h > MAX_SIDE.1 {
        return None;
    }
    let rgba = paint(&look, w, h, foil, small)?;
    let points = rgba.as_chunks::<4>().0.iter();
    Some(
        points
            .map(|&[r, g, b, a]| i32::from_be_bytes([a, r, g, b]))
            .collect(),
    )
}

/// What is said of each of `looks` (a list of `{tier, seed, heat}`) beside
/// it: `{finish, pattern}`, and what it melts to (`molten`, three colours);
/// or null for what is none.
pub fn facts(looks: &str) -> Value {
    let looks: Vec<Named> = serde_json::from_str(looks).unwrap_or_default();
    looks
        .into_iter()
        .take(MAX_ASKED)
        .map(|named| {
            named.look().map_or(Value::Null, |look| {
                let (finish, pattern) = look.facts();
                json!({ "finish": finish, "pattern": pattern, "molten": schatter_skin::molten(&look) })
            })
        })
        .collect()
}

/// The stars that stand over a picture of the rarest tier: `{x, y}` in per
/// cent of it, `sign` and `delay` in milliseconds.
pub fn stars_of(seed: &str) -> Value {
    let seed: String = seed.chars().take(MAX_SEED).collect();
    schatter_skin::stars(&seed, 16)
        .iter()
        .map(|s| json!({ "x": s.x, "y": s.y, "sign": s.sign, "delay": s.delay }))
        .collect()
}

/// An opening, from before the server has said what was in the case.
#[derive(Debug, Serialize, Deserialize)]
struct Reel {
    lead: Vec<Named>,
    tiles: Vec<Named>,
    travel: f64,
}

/// Every tier, the commonest first: its name in the words, how many of a
/// hundred cases hold it, and its colour (`0xrrggbb`); and how long items
/// fused into one of it take to run together, and the silence after that,
/// in seconds.
pub fn tiers() -> Value {
    (0..TIERS.len())
        .map(|i| {
            json!({
                "id": TIERS[i], "odds": ODDS[i], "colour": TIER_COLOUR[i],
                "melt": unbox::melt(i as u32), "hush": unbox::hush(i as u32),
            })
        })
        .collect()
}

/// A strip thrown by the odds, with nothing in it yet that was in a case.
pub fn throw() -> Value {
    let thrown = unbox::throw(LEAD, &mut unbox::chance());
    json!(Reel {
        lead: thrown.lead.iter().map(Named::from).collect(),
        tiles: thrown.tiles.iter().map(Named::from).collect(),
        travel: thrown.travel,
    })
}

/// `reel`, as [`throw`] gave it, and `won`, taken apart again.
fn planned(reel: &str, won: &str) -> Option<unbox::Plan> {
    let reel: Reel = serde_json::from_str(reel).ok()?;
    let won = serde_json::from_str::<Named>(won).ok()?.look()?;
    let tiles = reel.tiles.into_iter().take(unbox::TILES);
    let thrown = unbox::Thrown {
        lead: Vec::new(),
        tiles: tiles.map(Named::look).collect::<Option<_>>()?,
        travel: reel.travel,
    };
    Some(thrown.plan(won))
}

/// The course of an opening: the strip with `won` in its place, how far it
/// travels, when each tile's edge passes the mark and that tile's tier,
/// and how long each part of it takes, in seconds.
pub fn plan(reel: &str, won: &str) -> Value {
    let Some(plan) = planned(reel, won) else {
        return Value::Null;
    };
    json!({
        "tiles": plan.tiles.iter().map(Named::from).collect::<Vec<_>>(),
        "won": unbox::WON,
        "travel": plan.travel,
        "ticks": plan.ticks.iter().map(|(at, tier)| json!({ "at": at, "tier": tier })).collect::<Vec<_>>(),
        "jolt": unbox::JOLT, "roll": unbox::ROLL, "hold": unbox::HOLD,
    })
}

/// What is heard at the crucible, where items are fused.
#[derive(Deserialize)]
#[serde(tag = "fused", rename_all = "snake_case")]
enum Fused {
    /// The `n`th piece (from 0) of `of` is laid down, or taken `out`.
    Laid { n: usize, of: usize, out: bool },
    /// All `of` of them run together.
    Run { of: usize },
}

/// How that opening sounds, whole: one channel, 48 kHz. Without `motion`
/// only what was in the case is heard.
///
/// Where `reel` is a [`Fused`], it is the sound of the crucible instead:
/// the pieces that run together into `won` and what came of it, or one
/// piece laid down.
pub fn sound(reel: &str, won: &str, motion: bool, volume: f32) -> Option<Vec<i16>> {
    let volume = f64::from(volume);
    let all = match serde_json::from_str(reel) {
        Ok(Fused::Laid { n, of, out }) => unbox::laid_sound(n, of, out, volume),
        Ok(Fused::Run { of }) => {
            let made = serde_json::from_str::<Named>(won).ok()?.look()?;
            let mut all = if motion {
                unbox::fuse_sound(&made, of, volume)
            } else {
                Vec::new()
            };
            all.extend(unbox::reveal_sound(&made, volume));
            all
        }
        Err(_) => {
            let plan = planned(reel, won)?;
            let mut all = if motion {
                unbox::roll_sound(&plan, volume)
            } else {
                Vec::new()
            };
            all.extend(unbox::reveal_sound(&plan.tiles[unbox::WON], volume));
            all
        }
    };
    Some(
        all.iter()
            .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pictures `native/` is held to: one of every finish, as Chromium
    /// drew the web client's own. They come out here only with the resvg of
    /// `third_party/resvg`; with the one released, haze is all but empty
    /// and flames have no flames. And what is drawn is, point for point,
    /// what the native client draws.
    #[test]
    fn a_picture_is_the_one_every_other_client_shows() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../native/tests/skins");
        let mut finishes = std::collections::HashSet::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "png") {
                continue;
            }
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            let parts: Vec<&str> = name.split('-').collect();
            let tier: u32 = parts[0].parse().unwrap();
            let seed = u32::from_str_radix(parts[1], 16).unwrap();
            let heat: u32 = parts[2].parse().unwrap();
            let look = Look::of_item(tier, seed, heat).unwrap();
            finishes.insert(look.facts().0);

            let browser = image::open(&path).unwrap().to_rgba8();
            let (w, h) = browser.dimensions();
            let ours = draw(
                (tier as i32, look.seed.clone(), heat as i32),
                (w as i32, h as i32),
                true,
                false,
            )
            .unwrap();
            let native = paint(&look, w, h, true, false).unwrap();
            let (mut sum, mut far) = (0u64, 0usize);
            let points = browser.as_raw().chunks(4).zip(ours);
            for ((theirs, ours), native) in points.zip(native.chunks(4)) {
                let [a, r, g, b] = ours.to_be_bytes();
                assert_eq!([r, g, b, a], native, "{name}");
                let off = [0, 1, 2].map(|c| {
                    // Over the grey the browser's page had.
                    let a = u32::from(a);
                    let over = (u32::from(native[c]) * a + 128 * (255 - a) + 127) / 255;
                    u32::from(theirs[c]).abs_diff(over)
                });
                sum += off.iter().map(|&d| u64::from(d)).sum::<u64>();
                far += usize::from(off.iter().any(|&d| d > 24));
            }
            // The bounds `native/crates/skin` holds itself to.
            let pixels = f64::from(w * h);
            let (mean, far) = (sum as f64 / (3.0 * pixels), far as f64 / pixels);
            assert!(mean < 1.5 && far < 0.025, "{name}: {mean:.2}, {far:.4}");
        }
        assert_eq!(finishes.len(), 17, "{finishes:?}");
    }

    #[test]
    fn what_is_no_picture_is_none() {
        let some = |tier, heat, w, h| draw((tier, "1f".into(), heat), (w, h), false, true);
        assert_eq!(some(0, 0, 30, 10).unwrap().len(), 30 * 10);
        for (tier, heat, w, h) in [
            (5, 0, 30, 10),
            (-1, 0, 30, 10),
            (0, 1001, 30, 10),
            (0, -1, 30, 10),
            (0, 0, 0, 10),
            (0, 0, 30, -1),
            (0, 0, 601, 10),
            (0, 0, 30, i32::MAX),
        ] {
            assert!(some(tier, heat, w, h).is_none(), "{tier} {heat} {w} {h}");
        }
        // A seed as long as somebody likes is a key's worth of it.
        let long = draw((0, "k".repeat(100_000), 500), (30, 10), false, true);
        assert_eq!(long, draw((0, "k".repeat(128), 500), (30, 10), false, true));
    }

    #[test]
    fn facts_are_of_every_look_asked_about_and_of_no_more() {
        let said =
            facts(r#"[{"tier":4,"seed":"deadbeef","heat":731},{"tier":9,"seed":"1","heat":0}]"#);
        assert_eq!(
            said,
            json!([{ "finish": "sunrise", "pattern": 997, "molten": [0x25457a, 0x32aec1, 0xe9696a] }, null])
        );
        assert_eq!(facts("nonsense"), json!([]));
        assert_eq!(facts(r#"[{"tier":-1}]"#), json!([]));
        let many = format!(
            "[{}]",
            vec![r#"{"tier":0,"seed":"1","heat":0}"#; 3000].join(",")
        );
        assert_eq!(facts(&many).as_array().unwrap().len(), MAX_ASKED);
        let stars = stars_of("deadbeef");
        assert_eq!(stars.as_array().unwrap().len(), 16);
        assert_eq!(
            (&stars[0]["x"], &stars[0]["sign"]),
            (&json!(51.0), &json!("+"))
        );
    }

    #[test]
    fn the_crucible_sounds_and_ends_on_what_came_of_it() {
        let made = r#"{"tier":3,"seed":"ff","heat":500}"#;
        let run = sound(r#"{"fused":"run","of":10}"#, made, true, 1.0).unwrap();
        let calm = sound(r#"{"fused":"run","of":10}"#, made, false, 1.0).unwrap();
        let ahead = ((unbox::melt(3) + unbox::hush(3)) * 48_000.0) as usize;
        assert_eq!(run.len() - calm.len(), ahead);
        assert!(calm.iter().any(|s| s.unsigned_abs() > 1000));
        let piece = sound(
            r#"{"fused":"laid","n":3,"of":10,"out":false}"#,
            "",
            true,
            1.0,
        );
        assert!(piece.is_some_and(|p| p.len() < 48_000));
        // What came of it that is no item, and what is no request.
        assert!(sound(r#"{"fused":"run","of":10}"#, r#"{"tier":9}"#, true, 1.0).is_none());
        assert!(sound(r#"{"fused":"melted"}"#, made, true, 1.0).is_none());
        // Every picture says what it melts to.
        let said = facts(r#"[{"tier":2,"seed":"9e3779b9","heat":700}]"#);
        assert_eq!(said[0]["molten"], json!([0xc7310f, 0xf2701c, 0xffb347]));
    }

    #[test]
    fn an_opening_ends_on_what_was_in_the_case() {
        let reel = throw();
        assert_eq!(reel["lead"].as_array().unwrap().len(), LEAD);
        let won = r#"{"tier":3,"seed":"abc","heat":420}"#;
        let plan = plan(&reel.to_string(), won);
        assert_eq!(plan["tiles"][unbox::WON]["seed"], "abc");
        assert_eq!(plan["tiles"][0], reel["tiles"][0]);
        assert_eq!(plan["ticks"].as_array().unwrap().len(), unbox::WON);
        // Its sound is as long as it, and there without the strip too.
        let whole = sound(&reel.to_string(), won, true, 0.5).unwrap();
        let shown = sound(&reel.to_string(), won, false, 0.5).unwrap();
        let strip = (unbox::JOLT + unbox::ROLL + unbox::HOLD) * 48_000.0;
        assert_eq!(whole.len() - shown.len(), strip as usize);
        assert!(shown.iter().any(|s| s.unsigned_abs() > 1000));
        // What is no reel, or no item, opens nothing.
        for (reel, won) in [
            ("{}", won),
            ("", won),
            (&reel.to_string(), "{}"),
            (&reel.to_string(), r#"{"tier":7,"seed":"a","heat":0}"#),
        ] {
            assert_eq!(super::plan(reel, won), Value::Null);
            assert!(sound(reel, won, true, 1.0).is_none());
        }
        assert_eq!(
            tiers()[4],
            json!({
                "id": "gold", "odds": 1, "colour": 0xf0c24a,
                "melt": unbox::melt(4), "hush": unbox::hush(4),
            })
        );
    }
}
