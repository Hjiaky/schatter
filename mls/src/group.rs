//! One group, seen from inside ([`Member`]) and from outside ([`Outside`]).
//! Both take a commit through the same [`rules::check`], and both leave the
//! group as it was where a commit is not taken.

use std::collections::BTreeSet;
use std::sync::Arc;

use openmls::group::{
    GroupId, MlsGroup, MlsGroupCreateConfig, MlsGroupJoinConfig, PURE_PLAINTEXT_WIRE_FORMAT_POLICY,
    ProposalStore, PublicGroup, StagedCommit, StagedWelcome,
};
use openmls::messages::ConfirmationTag;
use openmls::prelude::{
    CapabilitiesPolicy, Extension, GroupContext, KeyPackage, LeafNodeIndex, LeafNodeLifetimePolicy,
    LeafNodeParameters, OpenMlsCrypto, OpenMlsSignaturePublicKey, ProcessedMessage,
    ProcessedMessageContent, ProtocolMessage, Sender, SignatureScheme, Verifiable,
};
use openmls_rust_crypto::RustCrypto;
use schatter_proto as proto;
use zeroize::Zeroizing;

use crate::blob::{Reader, Writer};
use crate::device::{Device, Statement, capabilities, check_package, lifetime, seconds};
use crate::rules::{self, Change, Refused, Roster};
use crate::store::{Provider, Shelf};
use crate::wire::{
    self, Package, State, pack, read_commit, read_info, read_tree, read_welcome, unpack,
};
use crate::{Error, MAX_COMMIT, MAX_INFO, MAX_TREE, MAX_WELCOME, Result, SUITE};

/// Which group of which channel: bound into everything in it, so that it
/// counts nowhere else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub server: String,
    pub channel: String,
    pub generation: u32,
}

impl Place {
    pub fn new(server: &str, channel: &str, generation: u32) -> Result<Self> {
        if !proto::is_hex(server, 64) || !proto::is_enc_channel(channel) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            server: server.to_owned(),
            channel: channel.to_owned(),
            generation,
        })
    }

    fn id(&self) -> GroupId {
        let mut id = hex::decode(format!("{}{}", self.server, self.channel)).unwrap_or_default();
        id.extend_from_slice(&self.generation.to_be_bytes());
        GroupId::from_slice(&id)
    }
}

/// What a device wants done to a group.
#[derive(Default)]
pub(crate) struct Wish {
    pub add: Vec<KeyPackage>,
    /// Places.
    pub remove: Vec<u32>,
    pub keepers: Option<BTreeSet<String>>,
}

/// A commit as it goes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub commit: Vec<u8>,
    pub info: Vec<u8>,
    pub welcome: Option<Vec<u8>>,
}

/// Why a device could not take a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// It is well made and does what nobody may do. No honest server passes
    /// that on.
    Refused(Refused),
    /// It does not open here, or is none.
    Bad,
    /// It takes this device out, and its person has another one in.
    Out,
}

impl From<Error> for Fault {
    fn from(_: Error) -> Self {
        Fault::Bad
    }
}

pub(crate) fn join_config() -> MlsGroupJoinConfig {
    MlsGroupJoinConfig::builder()
        .wire_format_policy(PURE_PLAINTEXT_WIRE_FORMAT_POLICY)
        .max_past_epochs(0)
        .number_of_resumption_psks(0)
        .use_ratchet_tree_extension(false)
        .build()
}

/// The commit in a message that was processed, and what it does.
fn inspect(
    place: &Place,
    group: &PublicGroup,
    message: ProcessedMessage,
) -> std::result::Result<(Change, Sender, StagedCommit), Fault> {
    let sender = message.sender().clone();
    // Bytes that mean nothing, which everybody would have to keep.
    if !message.aad().is_empty() {
        return Err(Fault::Refused(Refused::Content));
    }
    let ProcessedMessageContent::StagedCommitMessage(staged) = message.into_content() else {
        return Err(Fault::Bad);
    };
    let change = rules::check(&place.server, group, &sender, &staged).map_err(Fault::Refused)?;
    Ok((change, sender, *staged))
}

fn is_for(message: &ProtocolMessage, place: &Place, epoch: u64) -> bool {
    *message.group_id() == place.id() && message.epoch().as_u64() == epoch
}

// ----------------------------------------------------------------- inside

/// A group this device is in.
pub(crate) struct Member {
    pub place: Place,
    group: MlsGroup,
    provider: Provider,
}

impl Member {
    /// A new group with this device alone, whose person keeps it.
    pub fn create(
        crypto: &Arc<RustCrypto>,
        device: &Device,
        place: Place,
        now: i64,
    ) -> Result<(Self, State)> {
        let provider = Provider::new(crypto);
        let keepers = BTreeSet::from([device.statement.user.clone()]);
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(SUITE)
            .wire_format_policy(PURE_PLAINTEXT_WIRE_FORMAT_POLICY)
            .max_past_epochs(0)
            .number_of_resumption_psks(0)
            .use_ratchet_tree_extension(false)
            .lifetime(lifetime(now))
            .capabilities(capabilities())
            .with_group_context_extensions(
                rules::keepers_extension(&keepers).ok_or(Error::Identity)?,
            )
            .build();
        let credential = device.credential()?;
        let group = MlsGroup::new_with_group_id(&provider, device, &config, place.id(), credential)
            .map_err(|_| Error::Library)?;
        let made = Self {
            place,
            group,
            provider,
        };
        let state = made.state(device)?;
        Ok((made, state))
    }

    pub fn epoch(&self) -> u64 {
        self.group.epoch().as_u64()
    }

    /// Empty if the group is none of ours, which it cannot be.
    pub fn roster(&self) -> Roster {
        Roster::of(self.group.public_group()).unwrap_or(Roster {
            devices: Default::default(),
            keepers: Default::default(),
        })
    }

    /// The public state, signed by this device.
    pub fn state(&self, device: &Device) -> Result<State> {
        let info = self
            .group
            .export_group_info(&*self.provider.crypto, device, false)
            .map_err(|_| Error::Library)?;
        Ok(State {
            info: pack(&info)?.as_slice().into(),
            tree: pack(&self.group.export_ratchet_tree())?.as_slice().into(),
        })
    }

    /// Makes a commit, and leaves the group where it was until
    /// [`Member::confirm`]. Held to the rules here already: what others
    /// would refuse is not sent.
    pub fn commit(&mut self, device: &Device, wish: Wish) -> Result<Made> {
        let crypto = self.provider.crypto.clone();
        self.commit_by(&*crypto, device, wish, true)
    }

    /// As [`Member::commit`], with the cryptography of somebody else, and
    /// `lawful` or not: a test has one that lies, and one that breaks the
    /// rules.
    pub fn commit_by(
        &mut self,
        crypto: &impl OpenMlsCrypto,
        device: &Device,
        wish: Wish,
        lawful: bool,
    ) -> Result<Made> {
        // Alone, additions go without fresh keys: a commit that adds 32
        // would otherwise be half as large again (§9, "Bounds").
        let fresh = wish.add.is_empty();
        let mut builder = self
            .group
            .commit_builder()
            .consume_proposal_store(false)
            .force_self_update(fresh)
            .leaf_node_lifetime_policy(LeafNodeLifetimePolicy::Skip)
            .propose_adds(wish.add)
            .propose_removals(wish.remove.into_iter().map(LeafNodeIndex::new));
        if let Some(keepers) = wish.keepers {
            let list = rules::keepers_extension(&keepers).ok_or(Error::Identity)?;
            builder = builder
                .propose_group_context_extensions(list)
                .map_err(|_| Error::Library)?;
        }
        let bundle = builder
            .load_psks(&self.provider.shelf)
            .map_err(|_| Error::Library)?
            .create_group_info(true)
            .use_ratchet_tree_extension(false)
            .build(&*self.provider.crypto, crypto, device, |_| true)
            .map_err(|_| Error::Library)?
            .stage_commit(&self.provider)
            .map_err(|_| Error::Library)?;
        let sender = Sender::Member(self.group.own_leaf_index());
        let staged = self.group.pending_commit().ok_or(Error::Library)?;
        let allowed = rules::check(
            &self.place.server,
            self.group.public_group(),
            &sender,
            staged,
        );
        let (commit, welcome, info) = bundle.into_messages();
        let allowed = allowed.map(|_| ()).or_else(|why| match lawful {
            true => Err(Error::Refused(why)),
            false => Ok(()),
        });
        let made = allowed.and_then(|()| {
            Ok(Made {
                commit: pack(&commit)?,
                info: pack(&info.ok_or(Error::Library)?)?,
                welcome: welcome.as_ref().map(pack).transpose()?,
            })
        });
        // The library measures nothing; a commit no server takes is none.
        let fits = made.as_ref().is_ok_and(|m| {
            m.commit.len() <= MAX_COMMIT
                && m.info.len() <= MAX_INFO
                && m.welcome.as_ref().is_none_or(|w| w.len() <= MAX_WELCOME)
        });
        if !fits {
            self.cancel()?;
            return made.and(Err(Error::Refused(Refused::Bounds)));
        }
        made
    }

    /// The library's own, for a test that breaks the rules with it.
    #[cfg(all(test, feature = "testing"))]
    pub fn raw(&mut self) -> (&mut MlsGroup, &Provider) {
        (&mut self.group, &self.provider)
    }

    /// Forgets the commit that was made.
    pub fn cancel(&mut self) -> Result<()> {
        self.group
            .clear_pending_commit(&self.provider.shelf)
            .map_err(|_| Error::Library)
    }

    /// The commit that was made is the one that counts.
    pub fn confirm(&mut self) -> Result<Change> {
        let sender = Sender::Member(self.group.own_leaf_index());
        let staged = self.group.pending_commit().ok_or(Error::Library)?;
        let change = rules::check(
            &self.place.server,
            self.group.public_group(),
            &sender,
            staged,
        )
        .map_err(Error::Refused)?;
        self.group
            .merge_pending_commit(&self.provider)
            .map_err(|_| Error::Library)?;
        Ok(change)
    }

    /// Takes a commit of somebody else, which ends the one this device may
    /// have under way. `None` for the change where this device was taken
    /// out by it: the group is over for it then.
    pub fn take(&mut self, commit: &[u8]) -> std::result::Result<(Change, bool), Fault> {
        let message = read_commit(commit)?;
        if !is_for(&message, &self.place, self.epoch()) {
            return Err(Fault::Bad);
        }
        self.cancel()?;
        let processed = self
            .group
            .process_message_with_lifetime_policy(
                &self.provider,
                message,
                // Whoever was offline for a month takes what was good when it
                // was made; the server and the keeper looked then.
                LeafNodeLifetimePolicy::Skip,
            )
            .map_err(|_| Fault::Bad)?;
        let (change, _, staged) = inspect(&self.place, self.group.public_group(), processed)?;
        let out = staged.self_removed();
        // With what it was in, it can still follow and come in again.
        let me = self.group.own_leaf_node().and_then(Statement::of_leaf);
        if out && me.is_some_and(|me| !change.gone.contains(&me.user)) {
            return Err(Fault::Out);
        }
        self.group
            .merge_staged_commit(&self.provider, staged)
            .map_err(|_| Fault::Bad)?;
        Ok((change, out))
    }

    /// Comes in through a welcome, with the key package on `shelf`. Whether
    /// this is the group one thinks is for the caller to see
    /// ([`Member::same`]).
    pub fn welcomed(
        crypto: &Arc<RustCrypto>,
        device: &Device,
        place: Place,
        shelf: Shelf,
        welcome: &[u8],
        tree: &[u8],
    ) -> Result<(Self, Change)> {
        let provider = Provider::with(crypto, shelf);
        let welcome = read_welcome(welcome)?;
        if welcome.ciphersuite() != SUITE {
            return Err(Error::Invalid);
        }
        let staged = StagedWelcome::build_from_welcome(&provider, &join_config(), welcome)
            .map_err(|_| Error::Invalid)?
            .with_ratchet_tree(read_tree(tree)?)
            .leaf_node_lifetime_policy(LeafNodeLifetimePolicy::Skip)
            .build()
            .map_err(|_| Error::Invalid)?;
        if *staged.group_context().group_id() != place.id() {
            return Err(Error::Invalid);
        }
        let by = staged
            .welcome_sender()
            .ok()
            .and_then(Statement::of_leaf)
            .ok_or(Error::Invalid)?;
        let group = staged.into_group(&provider).map_err(|_| Error::Invalid)?;
        provider.shelf.forget_packages();
        let roster = rules::whole(&place.server, group.public_group()).map_err(Error::Refused)?;
        let me = &device.statement;
        if group.own_leaf_node().and_then(Statement::of_leaf).as_ref() != Some(me) {
            return Err(Error::Invalid);
        }
        // Somebody new is let in by a keeper. That their other devices came
        // before cannot be told from here, and then any device may add one.
        let others = roster
            .devices
            .values()
            .any(|d| d.user == me.user && d.key != me.key);
        if !roster.keepers.contains(&by.user) && !others {
            return Err(Error::Refused(Refused::NotKeeper));
        }
        let change = Change {
            by,
            joined: false,
            added: vec![me.clone()],
            removed: Vec::new(),
            let_in: if others {
                Vec::new()
            } else {
                vec![me.user.clone()]
            },
            gone: Vec::new(),
            keepers: None,
        };
        let group = Self {
            place,
            group,
            provider,
        };
        Ok((group, change))
    }

    /// Comes in by itself, out of the public state: the group it will be in
    /// once the commit is taken, and that commit.
    pub fn joining(
        crypto: &Arc<RustCrypto>,
        device: &Device,
        place: Place,
        state: &State,
    ) -> Result<(Self, Made)> {
        let provider = Provider::new(crypto);
        let (info, tree) = read_state(state)?;
        let verified = MlsGroup::external_commit_builder()
            .with_ratchet_tree(read_tree(&tree)?)
            .with_config(join_config())
            .leaf_node_lifetime_policy(LeafNodeLifetimePolicy::Skip)
            .verify_group(&provider, read_info(&info)?)
            .map_err(|_| Error::Invalid)?;
        if *verified.group_context().group_id() != place.id() {
            return Err(Error::Invalid);
        }
        let leaf = LeafNodeParameters::builder()
            .with_capabilities(capabilities())
            .with_capabilities_policy(CapabilitiesPolicy::Reject)
            .build();
        let (group, bundle) = verified
            .build_group(&provider, device.credential()?)
            .map_err(|_| Error::Invalid)?
            .leaf_node_parameters(leaf)
            .load_psks(&provider.shelf)
            .map_err(|_| Error::Library)?
            .create_group_info(true)
            .use_ratchet_tree_extension(false)
            .build(&*provider.crypto, &*provider.crypto, device, |_| true)
            .map_err(|_| Error::Invalid)?
            .finalize(&provider)
            .map_err(|_| Error::Invalid)?;
        let (commit, _, info) = bundle.into_messages();
        let made = Made {
            commit: pack(&commit)?,
            info: pack(&info.ok_or(Error::Library)?)?,
            welcome: None,
        };
        let group = Self {
            place,
            group,
            provider,
        };
        Ok((group, made))
    }

    /// Whether what `outside` followed to is this very group at this very
    /// epoch.
    pub fn same(&self, outside: &Outside) -> bool {
        self.group.public_group().group_context() == outside.group.group_context()
            && self.group.confirmation_tag() == outside.group.confirmation_tag()
    }

    /// `length` bytes out of this epoch's secret, for `label` alone (RFC
    /// 9420, §8.5).
    pub fn export<const N: usize>(&self, label: &str) -> Result<Zeroizing<[u8; N]>> {
        let secret = self
            .group
            .export_secret(&*self.provider.crypto, label, &[], N)
            .map_err(|_| Error::Library)?;
        let mut out = Zeroizing::new([0u8; N]);
        let bytes = secret.as_slice();
        if bytes.len() != N {
            return Err(Error::Library);
        }
        out.copy_from_slice(bytes);
        Ok(out)
    }

    /// As [`Outside::mark`].
    pub fn mark(&self) -> Result<String> {
        mark(
            self.group.public_group().group_context(),
            self.group.confirmation_tag(),
        )
    }

    /// What two people compare to see that they are in the same group.
    pub fn code(&self) -> String {
        code(self.group.epoch_authenticator().as_slice())
    }

    pub fn save(&self, out: &mut Writer) {
        out.num(self.place.generation.into());
        self.provider.shelf.save(out);
    }

    pub fn read(
        crypto: &Arc<RustCrypto>,
        server: &str,
        channel: &str,
        from: &mut Reader<'_>,
    ) -> Option<Self> {
        let place = Place::new(server, channel, from.int()?).ok()?;
        let provider = Provider::with(crypto, Shelf::read(from)?);
        let group = MlsGroup::load(&provider.shelf, &place.id()).ok()??;
        (*group.group_id() == place.id()).then_some(Self {
            place,
            group,
            provider,
        })
    }
}

/// A short name for a group at one epoch: the first half of the SHA-256 over
/// its context and confirmation tag, in hex. Everything that ever happened to
/// the group goes into both.
fn mark(context: &GroupContext, tag: &ConfirmationTag) -> Result<String> {
    let mut mark = wire::hash(&[pack(context)?, pack(tag)?].concat());
    mark.truncate(32);
    Ok(mark)
}

/// 30 digits in six groups of five, each from five bytes.
pub(crate) fn code(authenticator: &[u8]) -> String {
    let (parts, _) = authenticator.as_chunks::<5>();
    let digits = parts.iter().take(6).map(|part| {
        let n = part.iter().fold(0u64, |n, b| (n << 8) | u64::from(*b));
        format!("{:05}", n % 100_000)
    });
    digits.collect::<Vec<_>>().join(" ")
}

fn read_state(state: &State) -> Result<(Vec<u8>, Vec<u8>)> {
    let info = unpack(&state.info, MAX_INFO).ok_or(Error::Invalid)?;
    let tree = unpack(&state.tree, MAX_TREE).ok_or(Error::Invalid)?;
    Ok((info, tree))
}

// ---------------------------------------------------------------- outside

/// A group seen from outside: everybody's public keys and no secret. The
/// server follows each group with one, and a device the stretch it was not
/// in.
pub struct Outside {
    place: Place,
    group: PublicGroup,
    shelf: Shelf,
}

impl std::fmt::Debug for Outside {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Outside")
            .field("place", &self.place)
            .field("epoch", &self.epoch())
            .finish_non_exhaustive()
    }
}

/// What came with a commit, for a server to look at and to keep.
#[derive(Debug, Clone, Copy)]
pub struct With<'a> {
    pub info: &'a [u8],
    pub welcome: Option<&'a [u8]>,
    /// The time by which the key packages are held to theirs (ms).
    pub now: i64,
}

impl Outside {
    /// Starts to follow a group where its public state is `state`.
    pub fn new(crypto: &RustCrypto, place: Place, state: &State) -> Result<Self> {
        let (info, tree) = read_state(state)?;
        let info = read_info(&info)?;
        if *info.group_id() != place.id() || !only_external_pub(&info) {
            return Err(Error::Invalid);
        }
        let shelf = Shelf::default();
        let (group, _) = PublicGroup::from_external_with_lifetime_policy(
            crypto,
            &shelf,
            read_tree(&tree)?,
            info,
            ProposalStore::new(),
            LeafNodeLifetimePolicy::Skip,
        )
        .map_err(|_| Error::Invalid)?;
        rules::whole(&place.server, &group).map_err(Error::Refused)?;
        Ok(Self {
            place,
            group,
            shelf,
        })
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn epoch(&self) -> u64 {
        self.group.group_context().epoch().as_u64()
    }

    /// Whether `other` is the same group at the same epoch: everything that
    /// ever happened to it goes into what is compared.
    pub fn same(&self, other: &Self) -> bool {
        self.group.group_context() == other.group.group_context()
            && self.group.confirmation_tag() == other.group.confirmation_tag()
    }

    /// What a server says beside the epoch, so that whoever stands at another
    /// group with the same number notices: 32 hex digits.
    pub fn mark(&self) -> Result<String> {
        mark(self.group.group_context(), self.group.confirmation_tag())
    }

    pub fn roster(&self) -> Option<Roster> {
        Roster::of(&self.group)
    }

    /// The library's own, for a test that signs by hand.
    #[cfg(all(test, feature = "testing"))]
    pub(crate) fn context(&self) -> Result<Vec<u8>> {
        pack(self.group.group_context())
    }

    pub fn tree(&self) -> Result<Vec<u8>> {
        pack(&self.group.export_ratchet_tree())
    }

    /// Whether a group begins here, with one device of `keeper`, who keeps it.
    pub fn is_founded_by(&self, keeper: &str) -> bool {
        self.epoch() == 0
            && self.roster().is_some_and(|r| {
                r.devices.len() == 1
                    && r.has(keeper)
                    && r.keepers.len() == 1
                    && r.keepers.contains(keeper)
            })
    }

    /// Takes a commit. A server hands over what came `with` it, and nothing
    /// is taken unless that belongs to the commit; a client that follows
    /// has the commits alone.
    pub fn take(
        &mut self,
        crypto: &RustCrypto,
        commit: &[u8],
        with: Option<With<'_>>,
    ) -> Result<Change> {
        let message = read_commit(commit)?;
        if !is_for(&message, &self.place, self.epoch()) {
            return Err(Error::Invalid);
        }
        let policy = match with {
            Some(with) => LeafNodeLifetimePolicy::VerifyAt(seconds(with.now)),
            None => LeafNodeLifetimePolicy::Skip,
        };
        let processed = self
            .group
            .process_message_with_lifetime_policy(crypto, message, policy)
            .map_err(|_| Error::Invalid)?;
        let (change, sender, staged) =
            inspect(&self.place, &self.group, processed).map_err(|fault| match fault {
                Fault::Refused(why) => Error::Refused(why),
                Fault::Bad | Fault::Out => Error::Invalid,
            })?;
        if let Some(with) = with {
            self.belongs(crypto, commit, &with, &change, &sender, &staged)?;
        }
        self.group
            .merge_commit(&self.shelf, staged)
            .map_err(|_| Error::Library)?;
        Ok(change)
    }

    /// Whether the group info and the welcome are this commit's (§9, rule
    /// 8). What they hold for a member is sealed and nobody's to check.
    fn belongs(
        &self,
        crypto: &RustCrypto,
        commit: &[u8],
        with: &With<'_>,
        change: &Change,
        sender: &Sender,
        staged: &StagedCommit,
    ) -> Result<()> {
        let at = match sender {
            Sender::Member(at) => *at,
            _ => self
                .group
                .ext_commit_sender_index(staged)
                .map_err(|_| Error::Invalid)?,
        };
        let info = read_info(with.info)?;
        let key = hex::decode(&change.by.key).map_err(|_| Error::Invalid)?;
        let key = OpenMlsSignaturePublicKey::new(key.into(), SignatureScheme::ED25519)
            .map_err(|_| Error::Invalid)?;
        let member = matches!(sender, Sender::Member(_));
        let same_tag = tag_of_commit(commit, member) == tag_of_info(with.info);
        if info.group_context() != staged.group_context()
            || info.signer() != at
            || !only_external_pub(&info)
            || !same_tag
            || info.verify_no_out(crypto, &key).is_err()
        {
            return Err(Error::Invalid);
        }
        let mut added = Vec::new();
        for add in staged.add_proposals() {
            let package = add.add_proposal().key_package();
            added.push(package.hash_ref(crypto).map_err(|_| Error::Library)?);
        }
        let welcomed = match with.welcome {
            Some(welcome) => {
                let welcome = read_welcome(welcome)?;
                let to = welcome.secrets().iter().map(|s| s.new_member()).collect();
                if welcome.ciphersuite() != SUITE {
                    return Err(Error::Invalid);
                }
                to
            }
            None => Vec::new(),
        };
        let all = added.iter().all(|a| welcomed.contains(a));
        match all && added.len() == welcomed.len() {
            true => Ok(()),
            false => Err(Error::Invalid),
        }
    }
}

/// A group info holds the key to join with and nothing else.
fn only_external_pub(info: &openmls::messages::group_info::VerifiableGroupInfo) -> bool {
    let mut all = info.extensions().iter();
    matches!(
        (all.next(), all.next()),
        (Some(Extension::ExternalPub(_)), None)
    )
}

/// Bytes of a confirmation tag and of a membership tag: SHA-384 in this
/// suite. Behind each other at the end of a commit, each with its length
/// before it; the library does not hand them out.
const TAG: usize = 48;

fn tag_of_commit(commit: &[u8], member: bool) -> Option<&[u8]> {
    let end = match member {
        true => commit.len().checked_sub(TAG + 1)?,
        false => commit.len(),
    };
    commit.get(end.checked_sub(TAG)?..end)
}

/// Behind the tag of a group info: who signed it (4 bytes), and an Ed25519
/// signature with its length (2).
fn tag_of_info(info: &[u8]) -> Option<&[u8]> {
    let end = info.len().checked_sub(4 + 2 + 64)?;
    info.get(end.checked_sub(TAG)?..end)
}

// --------------------------------------------------------------- founding

/// How a group begins, for a server that is asked for a channel or a
/// restart and for a client that is told of one.
pub struct Founding;

impl Founding {
    /// What a keeper signs of it ([`proto::group_payload`]): SHA-256 over
    /// info and tree, each behind its length.
    pub fn hash(state: &State) -> Result<String> {
        let (info, tree) = read_state(state)?;
        let mut all = Writer::new();
        all.bytes(&info);
        all.bytes(&tree);
        Ok(wire::hash(&all.done()))
    }

    /// The group that `restart` begins, if its keeper signed it and is alone
    /// in it. Whether that person is a keeper is for whoever knows the group
    /// before to say.
    pub fn check(
        crypto: &RustCrypto,
        server: &str,
        channel: &str,
        restart: &wire::Restart,
    ) -> Result<Outside> {
        let place = Place::new(server, channel, restart.generation)?;
        let hash = Self::hash(&restart.state)?;
        let said = proto::group_payload(server, channel, restart.generation, &hash);
        if !rules::is_user(&restart.user) || !proto::verify(&restart.user, &said, &restart.sig) {
            return Err(Error::Invalid);
        }
        let group = Outside::new(crypto, place, &restart.state)?;
        match group.is_founded_by(&restart.user) {
            true => Ok(group),
            false => Err(Error::Invalid),
        }
    }
}

/// Opened key packages for a server that was handed one: see
/// [`check_package`].
pub fn package_of(server: &str, package: &Package, now: i64) -> Result<Statement> {
    let crypto = RustCrypto::default();
    let (_, by) = check_package(&crypto, server, &package.package, now)?;
    match by.user == package.user {
        true => Ok(by),
        false => Err(Error::Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What two people read out to each other is the same in every client.
    #[test]
    fn the_code() {
        let all: Vec<u8> = (0..48).collect();
        assert_eq!(code(&all), "09060 60585 12110 63635 15160 66685");
        assert_eq!(code(&[0xff; 48]), ["27775"; 6].join(" "));
    }
}
