//! Ten thousand messages as a channel has them: short ones, long ones that
//! wrap, bold, italic, code, links, mentions, spoilers, emoji and scripts
//! other than Latin. Made from a fixed seed.

use std::ops::Range;

use gpui::{FontStyle, FontWeight, HighlightStyle, Hsla, SharedString, UnderlineStyle, hsla, px};

pub struct Message {
    pub author: SharedString,
    pub color: Hsla,
    pub time: SharedString,
    pub text: SharedString,
    pub highlights: Vec<(Range<usize>, HighlightStyle)>,
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

const AUTHORS: &[&str] = &[
    "Olivia", "Mo", "Gus", "Ayşe", "Łukasz", "Chiyo", "Björn", "Mallory",
];
const WORDS: &[&str] = &[
    "the",
    "harbour",
    "is",
    "quiet",
    "tonight",
    "and",
    "nobody",
    "has",
    "seen",
    "ferry",
    "since",
    "morning",
    "we",
    "should",
    "ship",
    "it",
    "before",
    "weekend",
    "maybe",
    "after",
    "review",
    "voice",
    "works",
    "again",
    "on",
    "my",
    "machine",
    "look",
    "at",
    "this",
    "build",
    "failed",
    "twice",
    "then",
    "passed",
    "without",
    "a",
    "change",
    "größer",
    "naïve",
    "tokyo",
    "東京",
    "こんにちは",
    "спасибо",
    "🎉",
    "👍",
    "🚢",
    "😅",
    "really",
    "long",
    "word",
    "follows",
    "pneumonoultramicroscopicsilicovolcanoconiosis",
];

pub fn generate(count: usize) -> Vec<Message> {
    let mut rng = Rng(0x5eed_0f5c_4a77_e5d1);
    (0..count)
        .map(|n| {
            let who = rng.below(AUTHORS.len());
            let mut text = String::new();
            let mut highlights = Vec::new();
            // Mostly a line or two; now and then a wall of text.
            let pieces = match rng.below(20) {
                0 => 60 + rng.below(120),
                1..=4 => 15 + rng.below(30),
                _ => 1 + rng.below(12),
            };
            for _ in 0..pieces {
                if !text.is_empty() {
                    text.push(if rng.below(40) == 0 { '\n' } else { ' ' });
                }
                let start = text.len();
                let style = rng.below(24);
                match style {
                    0 => text.push_str(&format!("@{}", AUTHORS[rng.below(AUTHORS.len())])),
                    1 => text.push_str("https://example.org/a/rather/long/address?with=things"),
                    2 => text.push_str("cargo test --workspace"),
                    _ => text.push_str(WORDS[rng.below(WORDS.len())]),
                }
                if matches!(style, 3 | 4) {
                    for _ in 0..rng.below(4) {
                        text.push(' ');
                        text.push_str(WORDS[rng.below(WORDS.len())]);
                    }
                }
                let range = start..text.len();
                let highlight = match style {
                    0 => Some(HighlightStyle {
                        color: Some(hsla(0.58, 0.8, 0.72, 1.)),
                        background_color: Some(hsla(0.58, 0.6, 0.5, 0.2)),
                        ..Default::default()
                    }),
                    1 => Some(HighlightStyle {
                        color: Some(hsla(0.55, 0.9, 0.65, 1.)),
                        underline: Some(UnderlineStyle {
                            thickness: px(1.),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    2 => Some(HighlightStyle {
                        color: Some(hsla(0.08, 0.7, 0.7, 1.)),
                        background_color: Some(hsla(0., 0., 1., 0.07)),
                        ..Default::default()
                    }),
                    3 => Some(HighlightStyle {
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    }),
                    4 => Some(HighlightStyle {
                        font_style: Some(FontStyle::Italic),
                        ..Default::default()
                    }),
                    5 => Some(HighlightStyle {
                        // A spoiler: text on its own colour.
                        color: Some(hsla(0., 0., 0.3, 1.)),
                        background_color: Some(hsla(0., 0., 0.3, 1.)),
                        ..Default::default()
                    }),
                    _ => None,
                };
                if let Some(highlight) = highlight {
                    highlights.push((range, highlight));
                }
            }
            Message {
                author: AUTHORS[who].into(),
                color: hsla(who as f32 / AUTHORS.len() as f32, 0.55, 0.65, 1.),
                time: format!("{:02}:{:02}", (n / 60) % 24, n % 60).into(),
                text: text.into(),
                highlights,
            }
        })
        .collect()
}
