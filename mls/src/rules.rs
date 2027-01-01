//! What may happen to a group: one function, [`check`], which the server and
//! every client run over every commit (docs/design/channel-encryption.md, §9,
//! rules 2, 3, 4, 6 and 7). That a hostile server takes what these refuse
//! helps it nothing: no member does.

use std::collections::{BTreeMap, BTreeSet};

use openmls::group::{PublicGroup, StagedCommit};
use openmls::prelude::{
    Extension, ExtensionType, Extensions, GroupContext, LeafNode, LeafNodeIndex, Proposal,
    ProposalOrRefType, RequiredCapabilitiesExtension, Sender, UnknownExtension,
};
use openmls::treesync::LeafNodeSource;
use schatter_proto as proto;
use serde::{Deserialize, Serialize};

use crate::device::{Statement, sound_leaf, sound_package};
use crate::{KEEPERS, SUITE};

/// Devices in a group.
pub const MAX_DEVICES: usize = 200;
/// People in a group.
pub const MAX_PEOPLE: usize = 100;
/// Devices of one person.
pub const MAX_OWN: usize = 10;
/// Devices that one commit adds.
pub const MAX_ADDED: usize = 32;

/// Why a commit is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refused {
    /// It holds something no commit here does (rule 2).
    Content,
    /// A device whose identity did not vouch for it.
    Statement,
    /// Somebody new, let in by one who is no keeper (rule 3).
    NotKeeper,
    /// Whoever joined by themselves is not in the group, or took a place
    /// that is not theirs (rule 4).
    Stranger,
    /// The keepers were changed by one who is none, or to one who is not in
    /// the group (rule 6).
    Keepers,
    /// Too many (rule 7).
    Bounds,
}

/// What a commit did, for the lines in the channel: "Olivia let Mo in".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Who made it, and with which device.
    pub by: Statement,
    /// The device that made it came in with it, by itself.
    pub joined: bool,
    /// Devices that came in, the one that joined by itself not among them.
    pub added: Vec<Statement>,
    /// Devices that went. The old place of one that joined by itself is not
    /// among them.
    pub removed: Vec<Statement>,
    /// People who were not in before.
    pub let_in: Vec<String>,
    /// People of whom no device is left.
    pub gone: Vec<String>,
    /// The keepers from here on, where that changed.
    pub keepers: Option<Vec<String>>,
}

impl Change {
    /// Whether it did nothing but renew keys (rule 9).
    pub fn is_empty(&self) -> bool {
        !self.joined && self.added.is_empty() && self.removed.is_empty() && self.keepers.is_none()
    }
}

/// Who is in a group, by place, and who keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roster {
    pub devices: BTreeMap<u32, Statement>,
    pub keepers: BTreeSet<String>,
}

impl Roster {
    /// `None` where the group is none of ours. Signatures are not looked at:
    /// see [`whole`].
    pub(crate) fn of(group: &PublicGroup) -> Option<Self> {
        let devices = group
            .members()
            .map(|m| {
                Some((
                    m.index.u32(),
                    Statement::of(&m.credential, &m.signature_key)?,
                ))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            devices,
            keepers: keepers(group.group_context().extensions())?,
        })
    }

    pub fn has(&self, user: &str) -> bool {
        self.devices.values().any(|d| d.user == user)
    }

    pub fn people(&self) -> BTreeSet<&str> {
        self.devices.values().map(|d| d.user.as_str()).collect()
    }

    fn fits(&self) -> Result<(), Refused> {
        let mut own: BTreeMap<&str, usize> = BTreeMap::new();
        for device in self.devices.values() {
            *own.entry(&device.user).or_default() += 1;
        }
        if self.devices.len() > MAX_DEVICES
            || own.len() > MAX_PEOPLE
            || own.values().any(|n| *n > MAX_OWN)
        {
            return Err(Refused::Bounds);
        }
        if !self.keepers.iter().all(|k| own.contains_key(k.as_str())) {
            return Err(Refused::Keepers);
        }
        Ok(())
    }
}

/// The one thing every member has to know of beyond MLS itself. The library
/// lets an extension be changed only where the group asks for it like this.
fn required() -> Extension {
    Extension::RequiredCapabilities(RequiredCapabilitiesExtension::new(
        &[ExtensionType::Unknown(KEEPERS)],
        &[],
        &[],
    ))
}

/// What stands in a group's context: that everybody knows the keepers'
/// extension, and that extension. In it their ids one after the other, 32
/// bytes each, in order and each once, so that there is one way to write a
/// list.
pub(crate) fn keepers_extension(keepers: &BTreeSet<String>) -> Option<Extensions<GroupContext>> {
    let mut list = Vec::with_capacity(keepers.len() * 32);
    for id in keepers {
        list.extend_from_slice(&hex::decode(id).ok()?);
    }
    let list = Extension::Unknown(KEEPERS, UnknownExtension(list));
    Extensions::from_vec(vec![required(), list]).ok()
}

/// The keepers in a group's extensions; `None` if there is anything else.
fn keepers(extensions: &Extensions<GroupContext>) -> Option<BTreeSet<String>> {
    let mut all = extensions.iter();
    let (Some(first), Some(Extension::Unknown(KEEPERS, UnknownExtension(list))), None) =
        (all.next(), all.next(), all.next())
    else {
        return None;
    };
    let (ids, rest) = list.as_chunks::<32>();
    (*first == required()
        && rest.is_empty()
        && ids.len() <= MAX_PEOPLE
        && ids.is_sorted_by(|a, b| a < b))
    .then(|| ids.iter().map(hex::encode).collect())
}

/// Looks over a whole group, as one does who joins it: every device vouched
/// for, and nothing beyond the bounds.
pub(crate) fn whole(server: &str, group: &PublicGroup) -> Result<Roster, Refused> {
    if group.ciphersuite() != SUITE {
        return Err(Refused::Content);
    }
    let roster = Roster::of(group).ok_or(Refused::Content)?;
    // Before the signatures: what is too much is not worth checking.
    roster.fits()?;
    let leaf = |at: &u32| group.leaf(LeafNodeIndex::new(*at));
    if !roster
        .devices
        .keys()
        .all(|at| leaf(at).is_some_and(sound_leaf))
    {
        return Err(Refused::Content);
    }
    match roster.devices.values().all(|d| d.holds(server)) {
        true => Ok(roster),
        false => Err(Refused::Statement),
    }
}

/// Whether `commit`, which the library has found sound, may be made to
/// `group`, and what it does.
pub(crate) fn check(
    server: &str,
    group: &PublicGroup,
    sender: &Sender,
    commit: &StagedCommit,
) -> Result<Change, Refused> {
    let before = Roster::of(group).ok_or(Refused::Content)?;
    let mut after = before.clone();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut external = 0;
    let mut lists = 0;
    for queued in commit.queued_proposals() {
        // Inside the commit and by who makes it: nothing waits for somebody
        // else to commit it.
        if queued.proposal_or_ref_type() != ProposalOrRefType::Proposal || queued.sender() != sender
        {
            return Err(Refused::Content);
        }
        match queued.proposal() {
            Proposal::Add(add) => {
                let device = sound_package(server, add.key_package()).ok_or(Refused::Statement)?;
                added.push(device);
            }
            Proposal::Remove(remove) => {
                let at = remove.removed().u32();
                removed.push(after.devices.remove(&at).ok_or(Refused::Content)?);
            }
            Proposal::GroupContextExtensions(list) => {
                after.keepers = keepers(list.extensions()).ok_or(Refused::Content)?;
                lists += 1;
            }
            Proposal::ExternalInit(_) => external += 1,
            _ => return Err(Refused::Content),
        }
    }
    if added.len() > MAX_ADDED {
        return Err(Refused::Bounds);
    }
    let (by, joined) = match sender {
        Sender::Member(at) => {
            let by = before.devices.get(&at.u32()).ok_or(Refused::Content)?;
            // Fresh keys are for the same device: not another's, and not the
            // same one under another name.
            let path = commit.update_path_leaf_node();
            if external > 0 || lists > 1 || !path.is_none_or(|leaf| is_of(leaf, by)) {
                return Err(Refused::Content);
            }
            (by.clone(), false)
        }
        Sender::NewMemberCommit => {
            let leaf = commit.update_path_leaf_node().ok_or(Refused::Content)?;
            let by = Statement::of_leaf(leaf).ok_or(Refused::Statement)?;
            if !is_of(leaf, &by) || external != 1 || lists > 0 || !added.is_empty() {
                return Err(Refused::Content);
            }
            if !by.holds(server) {
                return Err(Refused::Statement);
            }
            // Of somebody who is in, and in no place but the device's own.
            let own = removed.iter().all(|d| d.key == by.key && d.user == by.user);
            if !before.has(&by.user) || !own || removed.len() > 1 {
                return Err(Refused::Stranger);
            }
            removed.clear();
            (by, true)
        }
        _ => return Err(Refused::Content),
    };
    // Where the new ones sit is the library's business: for the count any
    // places do that nobody has.
    let free = (0..).filter(|at| !before.devices.contains_key(at));
    let came = added.iter().chain(joined.then_some(&by));
    after.devices.extend(free.zip(came.cloned()));
    after.fits()?;

    let names = |roster: &Roster, other: &Roster| -> Vec<String> {
        let people = roster.people();
        let gone = people.into_iter().filter(|p| !other.has(p));
        gone.map(str::to_owned).collect()
    };
    let (let_in, gone) = (names(&after, &before), names(&before, &after));
    let keeper = before.keepers.contains(&by.user);
    if !let_in.is_empty() && !keeper {
        return Err(Refused::NotKeeper);
    }
    let changed = after.keepers != before.keepers;
    // Whoever takes somebody out takes them off this list as well, keeper or
    // not. Nothing else on it is for others to change.
    let without_gone = || {
        let stay = before.keepers.iter().filter(|k| !gone.contains(k));
        after.keepers.iter().eq(stay)
    };
    if changed && !keeper && !without_gone() {
        return Err(Refused::Keepers);
    }
    Ok(Change {
        by,
        joined,
        added,
        removed,
        let_in,
        gone,
        keepers: changed.then(|| after.keepers.into_iter().collect()),
    })
}

/// Whether a leaf that came with a commit is `device`'s.
fn is_of(leaf: &LeafNode, device: &Statement) -> bool {
    matches!(leaf.leaf_node_source(), LeafNodeSource::Commit(_))
        && sound_leaf(leaf)
        && Statement::of_leaf(leaf).as_ref() == Some(device)
}

/// Whether `id` can be somebody.
pub(crate) fn is_user(id: &str) -> bool {
    proto::is_hex(id, 64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roster(devices: impl IntoIterator<Item = usize>) -> Roster {
        let device = |person: usize, at: usize| Statement {
            user: format!("{person:064x}"),
            key: format!("{at:064x}"),
            kind: "web".into(),
            ts: 0,
            sig: String::new(),
        };
        let devices = devices.into_iter().enumerate();
        Roster {
            devices: devices.map(|(at, p)| (at as u32, device(p, at))).collect(),
            keepers: [format!("{:064x}", 0)].into(),
        }
    }

    #[test]
    fn a_group_has_an_end() {
        let bounds = Err(Refused::Bounds);
        assert_eq!(roster((0..200).map(|n| n / 2)).fits(), Ok(()));
        assert_eq!(roster((0..201).map(|n| n / 3)).fits(), bounds, "devices");
        assert_eq!(roster(0..100).fits(), Ok(()));
        assert_eq!(roster(0..101).fits(), bounds, "people");
        assert_eq!(roster([0; 10]).fits(), Ok(()));
        assert_eq!(roster([0; 11]).fits(), bounds, "devices of one");
        assert_eq!(roster([1]).fits(), Err(Refused::Keepers));
    }

    #[test]
    fn a_list_of_keepers_has_one_spelling() {
        let ids: BTreeSet<String> = (1..4).map(|n| format!("{n:064x}")).collect();
        let list = keepers_extension(&ids).unwrap();
        assert_eq!(keepers(&list), Some(ids));
        let of = |ids: &[u8]| {
            let bytes = ids.iter().flat_map(|n| [*n; 32]).collect();
            let list = Extension::Unknown(KEEPERS, UnknownExtension(bytes));
            keepers(&Extensions::from_vec(vec![required(), list]).unwrap())
        };
        assert!(of(&[]).is_some() && of(&[1, 2]).is_some());
        assert!(of(&[2, 1]).is_none() && of(&[1, 1]).is_none());
        assert!(of(&(0..=100).collect::<Vec<u8>>()).is_none(), "too many");
        assert!(keepers(&Extensions::empty()).is_none());
        assert!(keepers(&Extensions::single(required()).unwrap()).is_none());
    }
}
