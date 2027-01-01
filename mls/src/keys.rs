//! What an epoch gives (§1, §5): the key its messages are sealed with and
//! that key's name, and the key of what passes by. A device keeps the first
//! two for as long as it wants to read that stretch, with who was in the
//! group then; the last goes with its epoch.

use std::collections::BTreeMap;

use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::blob::{Reader, Writer};
use crate::group::Member;
use crate::rules::{MAX_PEOPLE, Roster};
use crate::seal::Sealer;
use crate::{Error, Result};

/// A stretch of a channel's life: the group's generation, and its epoch.
/// They rise together with the order of the messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct At {
    pub generation: u32,
    pub epoch: u64,
}

/// Epochs whose keys a device keeps for one channel. Past that it takes no
/// further commit: forgetting the oldest would let a server and one member
/// destroy a history. A group of a hundred at work makes a few hundred a
/// year.
pub const MAX_EPOCHS: usize = 20_000;
/// Comings and goings that are kept with them.
const MAX_SPANS: usize = 50_000;

/// The keys of the epoch a group is at.
pub(crate) struct Now {
    pub at: At,
    pub name: [u8; 16],
    pub text: Sealer,
    pub live: Sealer,
}

impl Now {
    pub fn of(group: &Member) -> Result<Self> {
        Ok(Self {
            at: At {
                generation: group.place.generation,
                epoch: group.epoch(),
            },
            name: *group.export("schatter-text-name-v1")?,
            text: Sealer::new(group.export("schatter-text-v1")?),
            live: Sealer::new(group.export("schatter-live-v1")?),
        })
    }
}

/// The key of an edit: out of the text key of the message's own epoch and
/// that of the epoch it is edited in, so that it opens for whoever has both.
pub(crate) fn edit_key(server: &str, channel: &str, of: &Sealer, now: &Sealer) -> Result<Sealer> {
    let mut both = Zeroizing::new([0u8; 64]);
    let (first, second) = both.split_at_mut(32);
    first.copy_from_slice(of.key());
    second.copy_from_slice(now.key());
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, both.as_slice())
        .expand(
            format!("schatter-ch-edit-key-v1\n{server}\n{channel}").as_bytes(),
            key.as_mut_slice(),
        )
        .map_err(|_| Error::Library)?;
    Ok(Sealer::new(key))
}

struct Kept {
    name: [u8; 16],
    text: Sealer,
}

/// The text keys of one channel, and who was in the group at each.
#[derive(Default)]
pub(crate) struct Keyring {
    epochs: BTreeMap<At, Kept>,
    /// For each person the stretches they were in, first and last epoch.
    people: BTreeMap<String, Vec<(At, At)>>,
}

impl Keyring {
    pub fn is_full(&self) -> bool {
        self.epochs.len() >= MAX_EPOCHS
            || self.people.values().map(Vec::len).sum::<usize>() + MAX_PEOPLE > MAX_SPANS
    }

    /// Notes the key of an epoch, later than every one before.
    pub fn add(&mut self, now: &Now, roster: &Roster) {
        let before = self.epochs.keys().next_back().copied();
        if before.is_some_and(|b| b >= now.at) {
            return;
        }
        for person in roster.people() {
            let spans = self.people.entry(person.to_owned()).or_default();
            match spans.last_mut() {
                Some((_, last)) if Some(*last) == before => *last = now.at,
                _ => spans.push((now.at, now.at)),
            }
        }
        let kept = Kept {
            name: now.name,
            text: now.text.clone(),
        };
        self.epochs.insert(now.at, kept);
    }

    pub fn first(&self) -> Option<At> {
        self.epochs.keys().next().copied()
    }

    pub fn last(&self) -> Option<At> {
        self.epochs.keys().next_back().copied()
    }

    /// The key of `at` and its name.
    pub fn get(&self, at: At) -> Option<(&Sealer, String)> {
        let kept = self.epochs.get(&at)?;
        Some((&kept.text, hex::encode(kept.name)))
    }

    pub fn was_in(&self, person: &str, at: At) -> bool {
        let spans = self.people.get(person);
        spans.is_some_and(|s| s.iter().any(|(first, last)| (*first..=*last).contains(&at)))
    }

    /// Who was in at the last epoch there is a key of.
    pub fn last_people(&self) -> Vec<&str> {
        let Some(last) = self.last() else {
            return Vec::new();
        };
        let people = self.people.keys().map(String::as_str);
        people.filter(|p| self.was_in(p, last)).collect()
    }

    pub fn save(&self) -> Zeroizing<Vec<u8>> {
        let mut out = Writer::new();
        let at = |out: &mut Writer, at: &At| {
            out.num(at.generation.into());
            out.num(at.epoch);
        };
        out.count(self.epochs.len());
        for (when, kept) in &self.epochs {
            at(&mut out, when);
            out.bytes(&kept.name);
            out.bytes(kept.text.key());
        }
        out.count(self.people.len());
        for (person, spans) in &self.people {
            out.bytes(person.as_bytes());
            out.count(spans.len());
            for (first, last) in spans {
                at(&mut out, first);
                at(&mut out, last);
            }
        }
        out.done()
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        let at = |from: &mut Reader<'_>| {
            Some(At {
                generation: from.int()?,
                epoch: from.num()?,
            })
        };
        let mut out = Self::default();
        for _ in 0..from.count()? {
            let when = at(&mut from)?;
            let name = from.array()?;
            let mut key = Zeroizing::new([0u8; 32]);
            key.copy_from_slice(from.bytes().filter(|k| k.len() == 32)?);
            let text = Sealer::new(key);
            out.epochs.insert(when, Kept { name, text });
        }
        for _ in 0..from.count()? {
            let person = from.text()?.to_owned();
            let spans = (0..from.count()?)
                .map(|_| Some((at(&mut from)?, at(&mut from)?)))
                .collect::<Option<_>>()?;
            out.people.insert(person, spans);
        }
        from.end()?;
        Some(out)
    }
}
