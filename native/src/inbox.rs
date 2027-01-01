//! The list of notifications behind the bell, as the web client keeps it
//! (`client/src/lib/inbox.ts`): what was said to this person or done to
//! what they wrote, on every server. It is the program's own, made of
//! frames every client gets anyway (messages that mention them, direct
//! messages, pokes, reactions to their messages), and kept in
//! `inbox.json` for the identity it was meant for.
//!
//! A reaction is known to be to one's own message from the log, or, for a
//! message no longer loaded, from the few words kept of each message of
//! one's own (`mine`), as the web client keeps them per server.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Entries kept; an older one gives way to a newer.
pub const MAX: usize = 100;
/// Characters of an entry's words.
pub const SNIPPET: usize = 140;
/// One's own messages remembered per server, the newest.
pub const MAX_MINE: usize = 200;
/// Servers whose messages of one's own are remembered.
const MAX_MINE_SERVERS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A message that names this person.
    Mention,
    /// A direct message.
    Dm,
    Poke,
    /// To a message of theirs.
    Reaction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: Kind,
    /// The server's address, as the program keeps it.
    pub server: String,
    /// Empty for a poke.
    pub channel: String,
    /// The message it is about; the poke's id for a poke.
    pub msg: String,
    /// Who did it.
    pub from: String,
    /// A reaction's emoji; empty otherwise.
    pub emoji: String,
    /// A few words: what the message says, the poke's line, or the
    /// message reacted to.
    pub text: String,
    /// When it reached this program, in milliseconds.
    pub at: i64,
    pub read: bool,
}

impl Entry {
    /// What makes two entries the same one: one per message for what is
    /// said to us; one per person, message and emoji for a reaction, so
    /// that the same reaction given again is not two.
    pub fn key(&self) -> String {
        match self.kind {
            Kind::Reaction => format!(
                "r {} {} {} {}",
                self.server, self.msg, self.from, self.emoji
            ),
            Kind::Poke => poke_key(&self.server, &self.msg),
            Kind::Mention | Kind::Dm => format!("m {} {}", self.server, self.msg),
        }
    }

    /// The entry, if it has the shape of one (what a server sent, or what
    /// a file held), with its words cut to size.
    fn checked(mut self, now: i64) -> Option<Self> {
        let id = |s: &str| {
            (1..=128).contains(&s.len())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        };
        let user = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        let server = s_len(&self.server, 256)
            && (self.server.starts_with("http://") || self.server.starts_with("https://"))
            && !self.server.chars().any(char::is_whitespace);
        let channel = match self.kind {
            Kind::Poke => self.channel.is_empty(),
            _ => id(&self.channel),
        };
        let emoji = match self.kind {
            Kind::Reaction => !self.emoji.is_empty() && self.emoji.len() <= 64,
            _ => self.emoji.is_empty(),
        };
        let at = (0..=now.saturating_add(60_000)).contains(&self.at);
        if !(server && channel && emoji && at && id(&self.msg) && user(&self.from)) {
            return None;
        }
        self.text = snippet(&self.text, SNIPPET);
        Some(self)
    }
}

/// The words of a message as the file may hold them.
fn words_kept(channel: &str, text: &str) -> String {
    match schatter_proto::is_enc_channel(channel) {
        true => String::new(),
        false => text.to_owned(),
    }
}

/// The key of the entry for a poke.
pub fn poke_key(server: &str, id: &str) -> String {
    format!("p {server} {id}")
}

fn s_len(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max
}

/// At most `max` characters of one line, cut between characters, with an
/// ellipsis where it was cut.
pub fn snippet(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut cut: String = line.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// A message of one's own, as far as a reaction to it needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct Mine {
    pub id: String,
    pub channel: String,
    pub text: String,
}

/// What `inbox.json` holds.
#[derive(Serialize, Deserialize)]
struct Saved {
    user: String,
    #[serde(default)]
    entries: Vec<Value>,
    /// Per server: `[id, channel, words]`, oldest first.
    #[serde(default)]
    mine: BTreeMap<String, Vec<(String, String, String)>>,
}

/// The notifications of every server, newest first, and the messages of
/// one's own a reaction may come to.
#[derive(Default)]
pub struct Inbox {
    user: String,
    entries: Vec<Entry>,
    mine: HashMap<String, VecDeque<Mine>>,
    /// Changed since it was last written.
    dirty: bool,
}

impl Inbox {
    pub fn new(user: &str) -> Self {
        Self {
            user: user.to_owned(),
            ..Self::default()
        }
    }

    /// What the file held, for `user`: anything of the wrong shape is
    /// left out, as is what was meant for another identity, anything from
    /// the future, and more than there may be. The file is the program's
    /// own, but also older and newer versions' and whoever can write there.
    pub fn read(text: &str, user: &str, now: i64) -> Self {
        let mut inbox = Self::new(user);
        let Ok(saved) = serde_json::from_str::<Saved>(text) else {
            return inbox;
        };
        if saved.user != user {
            return inbox;
        }
        for value in saved.entries.into_iter().take(MAX * 2) {
            if inbox.entries.len() >= MAX {
                break;
            }
            let Some(e) = serde_json::from_value::<Entry>(value)
                .ok()
                .and_then(|e| e.checked(now))
            else {
                continue;
            };
            let key = e.key();
            if inbox.entries.iter().all(|x| x.key() != key) {
                inbox.entries.push(e);
            }
        }
        inbox.entries.sort_by_key(|e| std::cmp::Reverse(e.at));
        for (server, list) in saved.mine.into_iter().take(MAX_MINE_SERVERS) {
            if server.len() > 256 {
                continue;
            }
            let skip = list.len().saturating_sub(MAX_MINE);
            for (id, channel, text) in list.into_iter().skip(skip) {
                inbox.note_mine(&server, &id, &channel, &text);
            }
        }
        inbox.dirty = false;
        inbox
    }

    /// What is written to the file; `None` when nothing changed since.
    pub fn take_write(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let saved = Saved {
            user: self.user.clone(),
            // What was written in an encrypted channel is on this disk only
            // sealed: here it would lie open.
            entries: self
                .entries
                .iter()
                .map(|e| Entry {
                    text: words_kept(&e.channel, &e.text),
                    ..e.clone()
                })
                .filter_map(|e| serde_json::to_value(e).ok())
                .collect(),
            mine: self
                .mine
                .iter()
                .map(|(server, list)| {
                    let list = list
                        .iter()
                        .map(|m| {
                            let text = words_kept(&m.channel, &m.text);
                            (m.id.clone(), m.channel.clone(), text)
                        })
                        .collect();
                    (server.clone(), list)
                })
                .collect(),
        };
        serde_json::to_string(&saved).ok()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn unread(&self) -> usize {
        self.entries.iter().filter(|e| !e.read).count()
    }

    /// Another identity: what was meant for the one before is not shown
    /// to it.
    pub fn set_user(&mut self, user: &str) {
        if user != self.user {
            *self = Self::new(user);
            self.dirty = true;
        }
    }

    /// `entry` at the top. The same entry again takes the place of the
    /// earlier one. What is beyond [`MAX`] goes from the server that has
    /// the most entries, its oldest first, so that one server cannot push
    /// every other server's entries off the list.
    pub fn add(&mut self, entry: Entry, now: i64) {
        let Some(e) = entry.checked(now) else { return };
        let key = e.key();
        self.entries.retain(|x| x.key() != key);
        self.entries.insert(0, e);
        while self.entries.len() > MAX {
            let mut count: HashMap<&str, usize> = HashMap::new();
            for x in &self.entries {
                *count.entry(x.server.as_str()).or_default() += 1;
            }
            let most = count.values().copied().max().unwrap_or(0);
            let at = self
                .entries
                .iter()
                .rposition(|x| count.get(x.server.as_str()) == Some(&most))
                .unwrap_or(self.entries.len() - 1);
            self.entries.remove(at);
        }
        self.dirty = true;
    }

    fn remove_where(&mut self, drop: impl Fn(&Entry) -> bool) {
        let before = self.entries.len();
        self.entries.retain(|e| !drop(e));
        self.dirty |= self.entries.len() != before;
    }

    fn mark_read_where(&mut self, pick: impl Fn(&Entry) -> bool) {
        for e in self.entries.iter_mut().filter(|e| !e.read && pick(e)) {
            e.read = true;
            self.dirty = true;
        }
    }

    /// A reaction taken back: its entry goes, read or not; it no longer
    /// says what is so.
    pub fn take_back(&mut self, server: &str, msg: &str, from: &str, emoji: &str) {
        self.remove_where(|e| {
            e.kind == Kind::Reaction
                && e.server == server
                && e.msg == msg
                && e.from == from
                && e.emoji == emoji
        });
    }

    /// What was said to us in a channel is read once the channel is;
    /// reactions are looked at one by one.
    pub fn channel_read(&mut self, server: &str, channel: &str) {
        self.mark_read_where(|e| {
            e.server == server && e.channel == channel && matches!(e.kind, Kind::Mention | Kind::Dm)
        });
    }

    pub fn mark_read(&mut self, key: &str) {
        self.mark_read_where(|e| e.key() == key);
    }

    pub fn mark_all_read(&mut self) {
        self.mark_read_where(|_| true);
    }

    /// The message is gone, and with it what there was to say about it.
    pub fn gone(&mut self, server: &str, msg: &str) {
        self.remove_where(|e| e.server == server && e.msg == msg && e.kind != Kind::Poke);
        if let Some(list) = self.mine.get_mut(server)
            && let Some(at) = list.iter().position(|m| m.id == msg)
        {
            list.remove(at);
            self.dirty = true;
        }
    }

    pub fn forget_server(&mut self, server: &str) {
        self.remove_where(|e| e.server == server);
        self.dirty |= self.mine.remove(server).is_some();
    }

    pub fn clear(&mut self) {
        self.dirty |= !self.entries.is_empty();
        self.entries.clear();
    }

    /// A message of one's own, from any of one's devices, sent now or
    /// loaded with history: a reaction to it is known as such later, also
    /// once its channel is no longer loaded. The newest [`MAX_MINE`] of a
    /// server, of [`MAX_MINE_SERVERS`] servers.
    pub fn note_mine(&mut self, server: &str, id: &str, channel: &str, text: &str) {
        if id.is_empty() || id.len() > 128 || channel.len() > 128 || server.len() > 256 {
            return;
        }
        if !self.mine.contains_key(server) && self.mine.len() >= MAX_MINE_SERVERS {
            return;
        }
        let list = self.mine.entry(server.to_owned()).or_default();
        if list.iter().any(|m| m.id == id) {
            return;
        }
        if list.len() >= MAX_MINE {
            list.pop_front();
        }
        list.push_back(Mine {
            id: id.to_owned(),
            channel: channel.to_owned(),
            text: snippet(text, SNIPPET),
        });
        self.dirty = true;
    }

    pub fn mine(&self, server: &str, id: &str) -> Option<&Mine> {
        self.mine.get(server)?.iter().find(|m| m.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn entry(kind: Kind, server: &str, msg: &str) -> Entry {
        Entry {
            kind,
            server: server.into(),
            channel: if kind == Kind::Poke { "" } else { "general" }.into(),
            msg: msg.into(),
            from: "ab".repeat(32),
            emoji: if kind == Kind::Reaction { "👍" } else { "" }.into(),
            text: "hello".into(),
            at: NOW,
            read: false,
        }
    }

    #[test]
    fn the_same_entry_again_takes_the_place_of_the_first() {
        let mut inbox = Inbox::new("me");
        inbox.add(entry(Kind::Mention, "https://a", "m1"), NOW);
        inbox.add(entry(Kind::Mention, "https://a", "m2"), NOW);
        inbox.add(entry(Kind::Mention, "https://a", "m1"), NOW);
        let msgs: Vec<&str> = inbox.entries().iter().map(|e| e.msg.as_str()).collect();
        assert_eq!(msgs, ["m1", "m2"]);
        // A reaction is one per person, message and emoji.
        let mut r = entry(Kind::Reaction, "https://a", "m1");
        inbox.add(r.clone(), NOW);
        r.emoji = "🎉".into();
        inbox.add(r, NOW);
        assert_eq!(inbox.entries().len(), 4);
        assert_eq!(inbox.unread(), 4);
    }

    #[test]
    fn one_server_cannot_push_the_others_off_the_list() {
        let mut inbox = Inbox::new("me");
        inbox.add(entry(Kind::Mention, "https://quiet", "q"), NOW);
        for n in 0..MAX * 3 {
            inbox.add(entry(Kind::Mention, "https://loud", &format!("m{n}")), NOW);
        }
        assert_eq!(inbox.entries().len(), MAX);
        assert!(inbox.entries().iter().any(|e| e.server == "https://quiet"));
        // The newest of the loud one stay.
        assert_eq!(inbox.entries()[0].msg, format!("m{}", MAX * 3 - 1));
    }

    #[test]
    fn what_has_not_the_shape_of_an_entry_is_not_added() {
        let mut inbox = Inbox::new("me");
        let mut bad = Vec::new();
        let mut e = entry(Kind::Mention, "https://a", "m");
        e.from = "not a key".into();
        bad.push(e);
        let mut e = entry(Kind::Mention, "ftp://a", "m");
        e.server = "ftp://a".into();
        bad.push(e);
        bad.push(entry(Kind::Mention, "https://a", "id with spaces"));
        bad.push(entry(Kind::Mention, "https://a", &"x".repeat(129)));
        let mut e = entry(Kind::Poke, "https://a", "p");
        e.channel = "general".into();
        bad.push(e);
        let mut e = entry(Kind::Mention, "https://a", "m");
        e.emoji = "👍".into();
        bad.push(e);
        let mut e = entry(Kind::Reaction, "https://a", "m");
        e.emoji.clear();
        bad.push(e);
        let mut e = entry(Kind::Mention, "https://a", "m");
        e.at = NOW + 3_600_000;
        bad.push(e);
        for e in bad {
            inbox.add(e, NOW);
        }
        assert!(inbox.entries().is_empty());
        // Words are one line, cut between characters.
        let mut e = entry(Kind::Dm, "https://a", "m");
        e.text = format!("a\n\n{}", "ü".repeat(500));
        inbox.add(e, NOW);
        let text = &inbox.entries()[0].text;
        assert_eq!(text.chars().count(), SNIPPET);
        assert!(text.starts_with("a ü") && text.ends_with('…'));
    }

    #[test]
    fn read_and_gone_as_the_web_client_has_them() {
        let mut inbox = Inbox::new("me");
        inbox.add(entry(Kind::Mention, "https://a", "m1"), NOW);
        inbox.add(entry(Kind::Reaction, "https://a", "m1"), NOW);
        inbox.add(entry(Kind::Poke, "https://a", "p1"), NOW);
        inbox.add(entry(Kind::Dm, "https://b", "m2"), NOW);
        // Reading the channel reads what was said there, not reactions.
        inbox.channel_read("https://a", "general");
        assert_eq!(inbox.unread(), 3);
        let poke = inbox.entries()[1].key();
        inbox.mark_read(&poke);
        assert_eq!(inbox.unread(), 2);
        // The message deleted: its entries go, the poke stays.
        inbox.gone("https://a", "m1");
        assert_eq!(inbox.entries().len(), 2);
        inbox.mark_all_read();
        assert_eq!(inbox.unread(), 0);
        inbox.forget_server("https://b");
        assert_eq!(inbox.entries().len(), 1);
        inbox.add(entry(Kind::Reaction, "https://a", "m3"), NOW);
        inbox.take_back("https://a", "m3", &"ab".repeat(32), "👍");
        assert_eq!(inbox.entries().len(), 1);
        inbox.clear();
        assert!(inbox.entries().is_empty());
    }

    /// Shown while the program runs, and not written down where it would lie
    /// open.
    #[test]
    fn the_words_of_encrypted_channels_are_not_in_the_file() {
        let secret = "0123456789abcdef0123456789abcdef";
        let mut inbox = Inbox::new("me");
        let e = Entry {
            channel: secret.into(),
            text: "the plan".into(),
            ..entry(Kind::Mention, "https://a", "m1")
        };
        inbox.add(e, NOW);
        inbox.note_mine("https://a", "x1", secret, "my plan");
        assert_eq!(inbox.entries()[0].text, "the plan");
        let text = inbox.take_write().unwrap();
        assert!(!text.contains("plan"), "{text}");
        let back = Inbox::read(&text, "me", NOW);
        assert_eq!(
            (back.entries().len(), back.entries()[0].text.as_str()),
            (1, "")
        );
        assert!(back.mine("https://a", "x1").is_some());
    }

    #[test]
    fn the_file_is_read_for_its_identity_and_nothing_more() {
        let mut inbox = Inbox::new("me");
        inbox.add(entry(Kind::Mention, "https://a", "m1"), NOW);
        inbox.note_mine("https://a", "x1", "general", "my words");
        let text = inbox.take_write().unwrap();
        // Written once for a change.
        assert!(inbox.take_write().is_none());
        let back = Inbox::read(&text, "me", NOW);
        assert_eq!(back.entries(), inbox.entries());
        assert_eq!(back.mine("https://a", "x1").unwrap().text, "my words");
        // Another identity starts with none.
        assert!(Inbox::read(&text, "someone else", NOW).entries().is_empty());
        // What is not an inbox is an empty one.
        for junk in [
            "",
            "[]",
            "{\"user\":5}",
            "null",
            "{\"user\":\"me\",\"entries\":7}",
        ] {
            assert!(Inbox::read(junk, "me", NOW).entries().is_empty());
        }
        // So many, of which those of the right shape count, once each.
        let mut many = vec![serde_json::json!({"kind": "nonsense"}); 10];
        for n in 0..MAX * 3 {
            many.push(
                serde_json::to_value(entry(Kind::Mention, "https://a", &format!("m{}", n % 150)))
                    .unwrap(),
            );
        }
        let text = serde_json::json!({"user": "me", "entries": many}).to_string();
        let back = Inbox::read(&text, "me", NOW);
        assert!(back.entries().len() <= MAX);
        let mut keys: Vec<String> = back.entries().iter().map(Entry::key).collect();
        keys.dedup();
        assert_eq!(keys.len(), back.entries().len());
    }

    #[test]
    fn ones_own_messages_are_remembered_up_to_an_end() {
        let mut inbox = Inbox::new("me");
        for n in 0..MAX_MINE + 50 {
            inbox.note_mine("https://a", &format!("x{n}"), "general", "w");
        }
        assert!(inbox.mine("https://a", "x0").is_none());
        assert!(
            inbox
                .mine("https://a", &format!("x{}", MAX_MINE + 49))
                .is_some()
        );
        for n in 0..MAX_MINE_SERVERS + 5 {
            inbox.note_mine(&format!("https://s{n}"), "x", "general", "w");
        }
        assert_eq!(inbox.mine.len(), MAX_MINE_SERVERS);
        assert!(inbox.mine.values().all(|l| l.len() <= MAX_MINE));
        // Another identity: nothing of the one before.
        inbox.set_user("other");
        assert!(
            inbox
                .mine("https://a", &format!("x{}", MAX_MINE + 49))
                .is_none()
        );
    }
}
