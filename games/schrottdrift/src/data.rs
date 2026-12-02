//! What the machines and the items are: numbers and names. Names are the
//! game's own, German as its design was written; what is said around them
//! comes in English and German.

/// Machine skins: every team may field each once.
pub const MODELS: usize = 8;
pub const KLINK: u8 = 0;
pub const MULL: u8 = 1;
pub const LOTSE: u8 = 2;
pub const PULS: u8 = 3;
pub const BASTION: u8 = 4;
pub const SAMMLER: u8 = 5;
pub const ECHO: u8 = 6;
pub const BAUKERL: u8 = 7;

pub const MODEL_NAME: [&str; MODELS] = [
    "Klink", "Mull", "Lotse", "Puls", "Bastion", "Sammler", "Echo", "Baukerl",
];
/// Former class abilities now use team ammunition like the other tools.
pub const BASE_ITEMS: usize = 21;
pub const ITEMS: usize = BASE_ITEMS + MODELS;

pub const BOHR: u8 = 0;
pub const SCHAUM: u8 = 1;
pub const IMPULS: u8 = 2;
pub const MAGNET: u8 = 3;
pub const SPLITTER: u8 = 4;
pub const REPARATUR: u8 = 5;
pub const WINDE: u8 = 6;
pub const SCHIRM: u8 = 7;
pub const HARZ: u8 = 8;
pub const NEBEL: u8 = 9;
pub const BOJE: u8 = 10;
pub const SPULE: u8 = 11;
pub const BANANA: u8 = 12;
pub const RELIC: u8 = 13;
pub const RAKETE: u8 = 14;
pub const NIETENSCHROT: u8 = 15;
pub const ZEITZUENDER: u8 = 16;
pub const ROSTMINE: u8 = 17;
pub const FALLSEGEL: u8 = 18;
pub const DROHNE: u8 = 19;
pub const SCHROTTREGEN: u8 = 20;

pub const ITEM_NAME: [&str; ITEMS] = [
    "Bohrladung",
    "Schaumfeld",
    "Impulsbombe",
    "Magnetanker",
    "Splitterblüte",
    "Reparaturdrohne",
    "Seilwinde",
    "Schrottschirm",
    "Klebeharz",
    "Störnebel",
    "Ortungsboje",
    "Lichtbogenspule",
    "Schrottbanane",
    "Heilige Nietengranate",
    "Schrottwerfer",
    "Nietenschrot",
    "Zeitzünderladung",
    "Rostmine",
    "Fallsegel",
    "Lenkdrohne",
    "Schrottregen",
    "Hakenlauf",
    "Untergrundpassage",
    "Windschuss",
    "Rückstoßring",
    "Stützmodus",
    "Schrottrecycling",
    "Terrainhörer",
    "Schrottsteg",
];

pub const ITEM_HELP: [(&str, &str); ITEMS] = [
    (
        "Drills up to 4 U through soft ground, then bursts (20, 1.5 U)",
        "Bohrt bis zu 4 U durch weichen Boden, dann Explosion (20, 1,5 U)",
    ),
    (
        "Places a foam block 3 x 2 U within 5 U as cover",
        "Setzt innerhalb von 5 U einen Schaumblock 3 x 2 U als Deckung",
    ),
    (
        "Up to 15 damage within 3 U and a hard push",
        "Bis zu 15 Schaden im Radius von 3 U und starker Rückstoß",
    ),
    (
        "Pulls machines within 2 U towards where it lands",
        "Zieht Maschinen im Umkreis von 2 U zum Einschlag",
    ),
    (
        "Splits at its highest point into three, 12 damage each",
        "Teilt sich am Scheitelpunkt in drei Splitter mit je 12 Schaden",
    ),
    (
        "Heals one of your machines within 6 U by 25",
        "Heilt eine eigene Maschine innerhalb von 6 U um 25 LP",
    ),
    (
        "Pulls one of your machines in sight up to 3 U to you",
        "Zieht eine eigene Maschine in Sicht bis zu 3 U heran",
    ),
    (
        "Takes up to 30 damage of the next hit on one of yours",
        "Fängt bis zu 30 Schaden des nächsten Treffers auf eine eigene Maschine ab",
    ),
    (
        "A sticky field 3 U wide: slows walking and sideways jumps",
        "Klebriges Feld, 3 U breit: bremst Laufen und Seitwärtssprünge",
    ),
    (
        "A cloud of 3 U in which no flight path is shown",
        "Wolke mit 3 U Radius, in der keine Flugbahn gezeigt wird",
    ),
    (
        "Your next attack from within 5 U of it shows more of its path",
        "Der nächste eigene Angriff aus bis zu 5 U Nähe zeigt mehr Flugbahn",
    ),
    (
        "A straight arc up to 5 U: 25 damage, 10 to the next enemy",
        "Gerader Lichtbogen bis 5 U: 25 Schaden, 10 auf den nächsten Gegner",
    ),
    (
        "Bursts on impact; three charges scatter and split again",
        "Explodiert beim Einschlag. Drei Ladungen fliegen auseinander und splittern erneut",
    ),
    (
        "Bounces, chimes, then blasts a wide area after three seconds",
        "Prallt ab, läutet und explodiert nach drei Sekunden mit großem Radius",
    ),
    (
        "A fast rocket on a flat trajectory",
        "Schnelle Rakete mit flacher Flugbahn",
    ),
    (
        "Five rivets fan out at short range",
        "Fünf Nieten streuen auf kurze Distanz",
    ),
    (
        "Bounces off surfaces and goes off after two seconds",
        "Prallt ab und explodiert nach zwei Sekunden",
    ),
    (
        "Arms on impact; until next round ends, goes off when an enemy walks close",
        "Scharf nach Aufprall; zündet bis Ende nächster Runde, wenn ein Gegner herangeht",
    ),
    (
        "Slows the next fall and prevents landing damage",
        "Bremst den nächsten Sturz und verhindert Fallschaden",
    ),
    (
        "Launch and steer at two waypoints. End turn detonates it.",
        "Starten, an zwei Wegpunkten lenken. Zug beenden löst die Explosion aus.",
    ),
    (
        "Calls down three charges along the marked columns",
        "Lässt drei Ladungen entlang der markierten Bahnen fallen",
    ),
    (
        "Pulls you to solid ground within 8 U",
        "Zieht dich bis zu 8 U an festes Gelände",
    ),
    (
        "Bores up to 5 U through soft ground",
        "Bohrt bis zu 5 U durch weichen Boden",
    ),
    (
        "A precise shot the wind hardly moves",
        "Präzisionsschuss, den der Wind kaum bewegt",
    ),
    (
        "Pushes nearby enemies and damages them",
        "Stößt Gegner in der Nähe weg und schadet ihnen",
    ),
    (
        "Halves damage and knockback",
        "Halbiert Schaden und Rückstoß",
    ),
    (
        "Turns a nearby scrap depot into ammunition",
        "Macht ein nahes Schrottdepot zu Munition",
    ),
    (
        "Marks brittle supports for extra blast damage",
        "Markiert brüchige Stützen für mehr Explosionsschaden",
    ),
    (
        "Builds a walkway up to 5 U long",
        "Baut einen bis zu 5 U langen Steg",
    ),
];

/// How an action is aimed.
pub const AIM_BALLISTIC: u8 = 0;
/// At a place the pointer names.
pub const AIM_PLACE: u8 = 1;
/// Along a direction only.
pub const AIM_LINE: u8 = 2;
/// Nothing to aim.
pub const AIM_NONE: u8 = 3;

pub const ITEM_AIM: [u8; ITEMS] = [
    AIM_BALLISTIC,
    AIM_PLACE,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_PLACE,
    AIM_PLACE,
    AIM_PLACE,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_LINE,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_BALLISTIC,
    AIM_NONE,
    AIM_BALLISTIC,
    AIM_PLACE,
    AIM_PLACE,
    AIM_LINE,
    AIM_BALLISTIC,
    AIM_NONE,
    AIM_NONE,
    AIM_NONE,
    AIM_NONE,
    AIM_PLACE,
];

/// The families a block of three crates has one of each of: attack,
/// position, support.
pub const FAMILY: [&[u8]; 3] = [
    &[
        BOHR,
        IMPULS,
        SPLITTER,
        SPULE,
        BANANA,
        RELIC,
        RAKETE,
        NIETENSCHROT,
        ZEITZUENDER,
        ROSTMINE,
        DROHNE,
        SCHROTTREGEN,
    ],
    &[SCHAUM, MAGNET, WINDE, HARZ],
    &[REPARATUR, SCHIRM, NEBEL, BOJE, FALLSEGEL],
];

/// An action as a command names it: 0 the standard shot, 2 and up an item.
pub const ACT_SHOT: u8 = 0;
pub const ACT_ITEM: u8 = 2;

/// Action 1 is reserved. The skin never changes what an action does.
pub fn skill_of(act: u8) -> Option<u8> {
    let skill = act.checked_sub(ACT_ITEM + BASE_ITEMS as u8)?;
    (usize::from(skill) < MODELS).then_some(skill)
}

pub fn aim_of(act: u8) -> u8 {
    if act == ACT_SHOT {
        AIM_BALLISTIC
    } else {
        act.checked_sub(ACT_ITEM)
            .and_then(|item| ITEM_AIM.get(usize::from(item)).copied())
            .unwrap_or(AIM_NONE)
    }
}

/// Attacks and traps commit the turn; support leaves it open.
pub fn ends_turn(act: u8) -> bool {
    if let Some(skill) = skill_of(act) {
        return matches!(skill, LOTSE | PULS);
    }
    act == ACT_SHOT
        || act.checked_sub(ACT_ITEM).is_some_and(|item| {
            matches!(
                item,
                BOHR | IMPULS
                    | MAGNET
                    | SPLITTER
                    | HARZ
                    | SPULE
                    | BANANA
                    | RELIC
                    | RAKETE
                    | NIETENSCHROT
                    | ZEITZUENDER
                    | ROSTMINE
                    | DROHNE
                    | SCHROTTREGEN
            )
        })
}

/// Team colours, as 0xRRGGBB.
pub const TEAM_COLOUR: [u32; 8] = [
    0xe8_5d_4a, 0x4a_9f_e8, 0x6c_c9_5b, 0xe8_c2_4a, 0xb9_7b_e8, 0x4a_d6_c8, 0xe8_8a_c4, 0xc8_c8_c8,
];
