//! What the machines and the items are: numbers and names. Names are the
//! game's own, German as its design was written; what is said around them
//! comes in English and German.

/// Machines: every team may field each once.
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
/// The ability of each, and its rounds of rest after it.
pub const ABILITY_NAME: [&str; MODELS] = [
    "Hakenlauf",
    "Untergrundpassage",
    "Windschuss",
    "Rückstoßring",
    "Stützmodus",
    "Schrottrecycling",
    "Terrainhörer",
    "Schrottsteg",
];
pub const COOLDOWN: [u16; MODELS] = [2, 3, 2, 3, 2, 3, 2, 3];

pub const ROLE: [(&str, &str); MODELS] = [
    (
        "Crane walker: pulls itself up to 8 U to solid ground",
        "Kranläufer: zieht sich bis zu 8 U an festes Gelände",
    ),
    (
        "Drill roller: bores up to 5 U through soft ground",
        "Bohrwalze: bohrt sich bis zu 5 U durch weichen Boden",
    ),
    (
        "Gyro: a precise shot the wind hardly moves",
        "Kreiselautomat: Präzisionsschuss, den der Wind kaum bewegt",
    ),
    (
        "Spring ball: pushes enemies within 3 U away",
        "Federkugel: stößt Gegner im Umkreis von 3 U weg",
    ),
    (
        "Riveted safe: halves damage and knockback",
        "Nietentresor: halbiert Schaden und Rückstoß",
    ),
    (
        "Sieve on tracks: turns a scrap depot into a charge",
        "Sieb auf Raupen: macht aus einem Schrottdepot eine Ladung",
    ),
    (
        "Sonar: marks brittle supports, +50 % damage to them",
        "Echolot: markiert brüchige Stützen, +50 % Schaden daran",
    ),
    (
        "Folding table: builds a walkway up to 5 U long",
        "Falttisch: baut einen bis zu 5 U langen Steg",
    ),
];

/// Items. The first three are what a team starts with two of.
pub const ITEMS: usize = 14;
pub const STARTERS: usize = 3;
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
];

pub const ABILITY_AIM: [u8; MODELS] = [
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
    &[BOHR, IMPULS, SPLITTER, SPULE, BANANA, RELIC],
    &[SCHAUM, MAGNET, WINDE, HARZ],
    &[REPARATUR, SCHIRM, NEBEL, BOJE],
];

/// An action as a command names it: 0 the standard shot, 1 the machine's
/// ability, 2 and up an item.
pub const ACT_SHOT: u8 = 0;
pub const ACT_ABILITY: u8 = 1;
pub const ACT_ITEM: u8 = 2;

/// How an action is aimed by the machine `model`.
pub fn aim_of(act: u8, model: u8) -> u8 {
    match act {
        ACT_SHOT => AIM_BALLISTIC,
        ACT_ABILITY => ABILITY_AIM
            .get(usize::from(model))
            .copied()
            .unwrap_or(AIM_NONE),
        _ => ITEM_AIM
            .get(usize::from(act - ACT_ITEM))
            .copied()
            .unwrap_or(AIM_NONE),
    }
}

/// Attacks and traps commit the turn; support leaves it open.
pub fn ends_turn(act: u8, model: u8) -> bool {
    match act {
        ACT_SHOT => true,
        ACT_ABILITY => matches!(model, LOTSE | PULS),
        _ => matches!(act - ACT_ITEM, BOHR | IMPULS | MAGNET | SPLITTER | HARZ | SPULE | BANANA | RELIC),
    }
}

/// Team colours, as 0xRRGGBB.
pub const TEAM_COLOUR: [u32; 8] = [
    0xe8_5d_4a, 0x4a_9f_e8, 0x6c_c9_5b, 0xe8_c2_4a, 0xb9_7b_e8, 0x4a_d6_c8, 0xe8_8a_c4, 0xc8_c8_c8,
];
