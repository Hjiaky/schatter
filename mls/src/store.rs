//! Where OpenMLS keeps the state of one group, or of one key package: a
//! [`Shelf`] in memory, which overwrites what it lets go of. The whole of it
//! is written down as one piece ([`Shelf::save`]), so that a state is there
//! or not and never half.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use openmls_rust_crypto::RustCrypto;
use openmls_traits::OpenMlsProvider;
use openmls_traits::storage::{CURRENT_VERSION, StorageProvider, traits};
use serde::Serialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use crate::blob::{Reader, Writer};

/// The state does not read, or cannot be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damaged;

impl fmt::Display for Damaged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the stored state of a group is damaged")
    }
}

impl std::error::Error for Damaged {}

type Entries = BTreeMap<Vec<u8>, Zeroizing<Vec<u8>>>;

/// What is stored of one thing, by a letter for its kind and its own key.
/// Each group has a shelf to itself, so no key names the group.
#[derive(Default)]
pub(crate) struct Shelf(Mutex<Entries>);

impl Shelf {
    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn key(kind: u8, of: &impl Serialize) -> Result<Vec<u8>, Damaged> {
        let mut key = vec![kind];
        serde_json::to_writer(&mut key, of).map_err(|_| Damaged)?;
        Ok(key)
    }

    fn put(&self, kind: u8, of: &impl Serialize, value: &impl Serialize) -> Result<(), Damaged> {
        // Counted first: a vector that grew would leave copies behind.
        struct Count(usize);
        impl std::io::Write for Count {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0 = self.0.saturating_add(bytes.len());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut count = Count(0);
        serde_json::to_writer(&mut count, value).map_err(|_| Damaged)?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(count.0));
        serde_json::to_writer(&mut *bytes, value).map_err(|_| Damaged)?;
        self.entries().insert(Self::key(kind, of)?, bytes);
        Ok(())
    }

    fn get<T: DeserializeOwned>(
        &self,
        kind: u8,
        of: &impl Serialize,
    ) -> Result<Option<T>, Damaged> {
        let key = Self::key(kind, of)?;
        self.entries()
            .get(&key)
            .map(|bytes| serde_json::from_slice(bytes).map_err(|_| Damaged))
            .transpose()
    }

    fn all<T: DeserializeOwned>(&self, kind: u8) -> Result<Vec<T>, Damaged> {
        let entries = self.entries();
        let of_kind = entries.iter().filter(|(key, _)| key.first() == Some(&kind));
        of_kind
            .map(|(_, bytes)| serde_json::from_slice(bytes).map_err(|_| Damaged))
            .collect()
    }

    fn delete(&self, kind: u8, of: &impl Serialize) -> Result<(), Damaged> {
        let key = Self::key(kind, of)?;
        self.entries().remove(&key);
        Ok(())
    }

    fn clear(&self, kind: u8) -> Result<(), Damaged> {
        self.entries().retain(|key, _| key.first() != Some(&kind));
        Ok(())
    }

    /// Forgets the key packages: a group that was joined through one needs
    /// it no more, and its private half must not lie about in every group.
    pub(crate) fn forget_packages(&self) {
        let _ = self.clear(PACKAGE);
    }

    pub(crate) fn copy(&self) -> Self {
        Self(Mutex::new(self.entries().clone()))
    }

    pub(crate) fn save(&self, out: &mut Writer) {
        let entries = self.entries();
        out.count(entries.len());
        for (key, value) in &*entries {
            out.bytes(key);
            out.bytes(value);
        }
    }

    pub(crate) fn read(from: &mut Reader<'_>) -> Option<Self> {
        let mut entries = Entries::new();
        for _ in 0..from.count()? {
            let key = from.bytes()?.to_vec();
            entries.insert(key, Zeroizing::new(from.bytes()?.to_vec()));
        }
        Some(Self(Mutex::new(entries)))
    }
}

/// What OpenMLS is handed: its cryptography, one for the whole program, and
/// the shelf of the group it is to work on.
pub(crate) struct Provider {
    pub crypto: Arc<RustCrypto>,
    pub shelf: Shelf,
}

impl Provider {
    pub fn new(crypto: &Arc<RustCrypto>) -> Self {
        Self::with(crypto, Shelf::default())
    }

    pub fn with(crypto: &Arc<RustCrypto>, shelf: Shelf) -> Self {
        Self {
            crypto: crypto.clone(),
            shelf,
        }
    }
}

impl OpenMlsProvider for Provider {
    type CryptoProvider = RustCrypto;
    type RandProvider = RustCrypto;
    type StorageProvider = Shelf;

    fn storage(&self) -> &Shelf {
        &self.shelf
    }

    fn crypto(&self) -> &RustCrypto {
        &self.crypto
    }

    fn rand(&self) -> &RustCrypto {
        &self.crypto
    }
}

const CONFIG: u8 = b'c';
const OWN_LEAF: u8 = b'l';
const PROPOSAL: u8 = b'p';
const TREE: u8 = b't';
const TRANSCRIPT: u8 = b'i';
const CONTEXT: u8 = b'x';
const TAG: u8 = b'g';
const STATE: u8 = b's';
const SECRETS: u8 = b'm';
const RESUMPTION: u8 = b'r';
const INDEX: u8 = b'n';
const EPOCH: u8 = b'e';
const SIGNING: u8 = b'S';
const KEY_PAIR: u8 = b'K';
const EPOCH_PAIRS: u8 = b'E';
const PACKAGE: u8 = b'P';
const PSK: u8 = b'Q';

/// What there is one of in a group.
macro_rules! single {
    ($kind:ident, $put:ident, $get:ident, $delete:ident, $type:ident) => {
        fn $put<G: traits::GroupId<V>, T: traits::$type<V>>(
            &self,
            _: &G,
            value: &T,
        ) -> Result<(), Damaged> {
            self.put($kind, &(), value)
        }

        fn $get<G: traits::GroupId<V>, T: traits::$type<V>>(
            &self,
            _: &G,
        ) -> Result<Option<T>, Damaged> {
            self.get($kind, &())
        }

        fn $delete<G: traits::GroupId<V>>(&self, _: &G) -> Result<(), Damaged> {
            self.clear($kind)
        }
    };
}

/// What lies under a key of its own.
macro_rules! keyed {
    ($kind:ident, $put:ident, $get:ident, $delete:ident, $key:ident, $type:ident) => {
        fn $put<K: traits::$key<V>, T: traits::$type<V>>(
            &self,
            of: &K,
            value: &T,
        ) -> Result<(), Damaged> {
            self.put($kind, of, value)
        }

        fn $delete<K: traits::$key<V>>(&self, of: &K) -> Result<(), Damaged> {
            self.delete($kind, of)
        }

        keyed!(@get $kind, $get, $key, $type);
    };
    // The trait names some of these in another order.
    (@get $kind:ident, $get:ident, EncryptionKey, $type:ident) => {
        fn $get<T: traits::$type<V>, K: traits::EncryptionKey<V>>(
            &self,
            of: &K,
        ) -> Result<Option<T>, Damaged> {
            self.get($kind, of)
        }
    };
    (@get $kind:ident, $get:ident, PskId, $type:ident) => {
        fn $get<T: traits::$type<V>, K: traits::PskId<V>>(
            &self,
            of: &K,
        ) -> Result<Option<T>, Damaged> {
            self.get($kind, of)
        }
    };
    (@get $kind:ident, $get:ident, $key:ident, $type:ident) => {
        fn $get<K: traits::$key<V>, T: traits::$type<V>>(
            &self,
            of: &K,
        ) -> Result<Option<T>, Damaged> {
            self.get($kind, of)
        }
    };
}

const V: u16 = CURRENT_VERSION;

impl StorageProvider<V> for Shelf {
    type Error = Damaged;

    single!(
        CONFIG,
        write_mls_join_config,
        mls_group_join_config,
        delete_group_config,
        MlsGroupJoinConfig
    );
    single!(
        TRANSCRIPT,
        write_interim_transcript_hash,
        interim_transcript_hash,
        delete_interim_transcript_hash,
        InterimTranscriptHash
    );
    single!(
        CONTEXT,
        write_context,
        group_context,
        delete_context,
        GroupContext
    );
    single!(
        TAG,
        write_confirmation_tag,
        confirmation_tag,
        delete_confirmation_tag,
        ConfirmationTag
    );
    single!(
        SECRETS,
        write_message_secrets,
        message_secrets,
        delete_message_secrets,
        MessageSecrets
    );
    single!(
        RESUMPTION,
        write_resumption_psk_store,
        resumption_psk_store,
        delete_all_resumption_psk_secrets,
        ResumptionPskStore
    );
    single!(
        INDEX,
        write_own_leaf_index,
        own_leaf_index,
        delete_own_leaf_index,
        LeafNodeIndex
    );
    single!(
        EPOCH,
        write_group_epoch_secrets,
        group_epoch_secrets,
        delete_group_epoch_secrets,
        GroupEpochSecrets
    );
    single!(TREE, write_tree, tree, delete_tree, TreeSync);

    keyed!(
        SIGNING,
        write_signature_key_pair,
        signature_key_pair,
        delete_signature_key_pair,
        SignaturePublicKey,
        SignatureKeyPair
    );
    keyed!(
        KEY_PAIR,
        write_encryption_key_pair,
        encryption_key_pair,
        delete_encryption_key_pair,
        EncryptionKey,
        HpkeKeyPair
    );
    keyed!(
        PACKAGE,
        write_key_package,
        key_package,
        delete_key_package,
        HashReference,
        KeyPackage
    );
    keyed!(PSK, write_psk, psk, delete_psk, PskId, PskBundle);

    fn write_group_state<S: traits::GroupState<V>, G: traits::GroupId<V>>(
        &self,
        _: &G,
        state: &S,
    ) -> Result<(), Damaged> {
        self.put(STATE, &(), state)
    }

    fn group_state<S: traits::GroupState<V>, G: traits::GroupId<V>>(
        &self,
        _: &G,
    ) -> Result<Option<S>, Damaged> {
        self.get(STATE, &())
    }

    fn delete_group_state<G: traits::GroupId<V>>(&self, _: &G) -> Result<(), Damaged> {
        self.clear(STATE)
    }

    // A leaf of one's own beyond the one in the tree, and a proposal that
    // waits for a commit, belong to what is not done here (§4.4). Kept all
    // the same: this is what the library was promised.
    fn append_own_leaf_node<G: traits::GroupId<V>, L: traits::LeafNode<V>>(
        &self,
        _: &G,
        leaf: &L,
    ) -> Result<(), Damaged> {
        let at = self
            .entries()
            .keys()
            .filter(|key| key.first() == Some(&OWN_LEAF))
            .count();
        // Written wide, so that the order of the keys is theirs.
        self.put(OWN_LEAF, &format!("{at:010}"), leaf)
    }

    fn own_leaf_nodes<G: traits::GroupId<V>, L: traits::LeafNode<V>>(
        &self,
        _: &G,
    ) -> Result<Vec<L>, Damaged> {
        self.all(OWN_LEAF)
    }

    fn delete_own_leaf_nodes<G: traits::GroupId<V>>(&self, _: &G) -> Result<(), Damaged> {
        self.clear(OWN_LEAF)
    }

    fn queue_proposal<
        G: traits::GroupId<V>,
        R: traits::ProposalRef<V>,
        Q: traits::QueuedProposal<V>,
    >(
        &self,
        _: &G,
        of: &R,
        proposal: &Q,
    ) -> Result<(), Damaged> {
        self.put(PROPOSAL, of, &(of, proposal))
    }

    fn queued_proposal_refs<G: traits::GroupId<V>, R: traits::ProposalRef<V>>(
        &self,
        _: &G,
    ) -> Result<Vec<R>, Damaged> {
        let all: Vec<(R, serde::de::IgnoredAny)> = self.all(PROPOSAL)?;
        Ok(all.into_iter().map(|(of, _)| of).collect())
    }

    fn queued_proposals<
        G: traits::GroupId<V>,
        R: traits::ProposalRef<V>,
        Q: traits::QueuedProposal<V>,
    >(
        &self,
        _: &G,
    ) -> Result<Vec<(R, Q)>, Damaged> {
        self.all(PROPOSAL)
    }

    fn remove_proposal<G: traits::GroupId<V>, R: traits::ProposalRef<V>>(
        &self,
        _: &G,
        of: &R,
    ) -> Result<(), Damaged> {
        self.delete(PROPOSAL, of)
    }

    fn clear_proposal_queue<G: traits::GroupId<V>, R: traits::ProposalRef<V>>(
        &self,
        _: &G,
    ) -> Result<(), Damaged> {
        self.clear(PROPOSAL)
    }

    fn write_encryption_epoch_key_pairs<
        G: traits::GroupId<V>,
        E: traits::EpochKey<V>,
        H: traits::HpkeKeyPair<V>,
    >(
        &self,
        _: &G,
        epoch: &E,
        leaf: u32,
        pairs: &[H],
    ) -> Result<(), Damaged> {
        self.put(EPOCH_PAIRS, &(epoch, leaf), &pairs)
    }

    fn encryption_epoch_key_pairs<
        G: traits::GroupId<V>,
        E: traits::EpochKey<V>,
        H: traits::HpkeKeyPair<V>,
    >(
        &self,
        _: &G,
        epoch: &E,
        leaf: u32,
    ) -> Result<Vec<H>, Damaged> {
        Ok(self.get(EPOCH_PAIRS, &(epoch, leaf))?.unwrap_or_default())
    }

    fn delete_encryption_epoch_key_pairs<G: traits::GroupId<V>, E: traits::EpochKey<V>>(
        &self,
        _: &G,
        epoch: &E,
        leaf: u32,
    ) -> Result<(), Damaged> {
        self.delete(EPOCH_PAIRS, &(epoch, leaf))
    }

    fn delete_all_encryption_epoch_key_pairs<G: traits::GroupId<V>>(
        &self,
        _: &G,
    ) -> Result<(), Damaged> {
        self.clear(EPOCH_PAIRS)
    }
}
