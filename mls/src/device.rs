//! A device: the signing key an installation makes for itself on one server,
//! and its identity's word that it is theirs. Device and word together are
//! the member of a group (docs/design/channel-encryption.md, §4.1), so that
//! every member checks whose a device is without asking the server.

use std::fmt;

use ed25519_dalek::{Signer as _, SigningKey};
use openmls::prelude::{
    BasicCredential, Capabilities, Ciphersuite, Credential, CredentialType, CredentialWithKey,
    ExtensionType, KeyPackage, KeyPackageIn, LeafNode, LeafNodeLifetimePolicy, Lifetime,
    OpenMlsCrypto, ProtocolVersion, SignatureScheme,
};
use openmls_traits::signatures::{Signer, SignerError};
use schatter_proto as proto;
use serde::{Deserialize, Serialize};

use crate::store::Provider;
use crate::wire::{Package, exact, unpack};
use crate::{Error, KEEPERS, MAX_PACKAGE, Result, SUITE};

/// Seconds a key package can be used for: as long as the library takes one
/// for (12 weeks), with an hour for clocks that go wrong.
const PACKAGE_LIFE: u64 = 60 * 60 * 24 * 28 * 3;
const CLOCK_SLACK: u64 = 60 * 60;

/// What an identity says of a device: this key is mine, on this server.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Statement {
    /// The identity.
    pub user: String,
    /// The device's signing key, in hex.
    pub key: String,
    /// One of [`proto::DEVICE_KINDS`]: the device's own word, no more.
    pub kind: String,
    pub ts: i64,
    pub sig: String,
}

/// Bytes of a statement as a credential: identity, kind, time, signature.
const CREDENTIAL: usize = 32 + 1 + 8 + 64;

impl Statement {
    /// Whether the identity said this, on this server.
    pub fn holds(&self, server: &str) -> bool {
        proto::is_hex(&self.key, 64)
            && (0..=proto::MAX_TIME_MS).contains(&self.ts)
            && proto::DEVICE_KINDS.contains(&self.kind.as_str())
            && proto::verify(
                &self.user,
                &proto::device_payload(server, &self.key, &self.kind, self.ts),
                &self.sig,
            )
    }

    fn credential(&self) -> Option<Credential> {
        let kind = proto::DEVICE_KINDS.iter().position(|k| *k == self.kind)?;
        let mut out = Vec::with_capacity(CREDENTIAL);
        out.extend_from_slice(&hex::decode(&self.user).ok()?);
        out.push(u8::try_from(kind).ok()?);
        out.extend_from_slice(&self.ts.to_be_bytes());
        out.extend_from_slice(&hex::decode(&self.sig).ok()?);
        (out.len() == CREDENTIAL).then(|| BasicCredential::new(out).into())
    }

    /// What a credential says of the device `key`. Not whether it holds.
    pub(crate) fn of(credential: &Credential, key: &[u8]) -> Option<Self> {
        let basic = BasicCredential::try_from(credential.clone()).ok()?;
        let bytes: &[u8; CREDENTIAL] = basic.identity().try_into().ok()?;
        let (user, rest) = bytes.split_first_chunk::<32>()?;
        let (kind, rest) = rest.split_first()?;
        let (ts, sig) = rest.split_first_chunk::<8>()?;
        Some(Self {
            user: hex::encode(user),
            key: hex::encode(key),
            kind: (*proto::DEVICE_KINDS.get(usize::from(*kind))?).to_owned(),
            ts: i64::from_be_bytes(*ts),
            sig: hex::encode(sig),
        })
    }

    pub(crate) fn of_leaf(leaf: &LeafNode) -> Option<Self> {
        Self::of(leaf.credential(), leaf.signature_key().as_slice())
    }
}

/// This device: its statement and the private half of its key.
pub struct Device {
    pub(crate) statement: Statement,
    secret: SigningKey,
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Device").field(&self.statement).finish()
    }
}

impl Device {
    /// A new one of `user`, of which `sign` makes their signature.
    pub(crate) fn new(
        server: &str,
        user: &str,
        kind: &str,
        ts: i64,
        sign: &dyn Fn(&str) -> String,
    ) -> Result<Self> {
        let mut seed = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::fill(seed.as_mut_slice()).map_err(|_| Error::Random)?;
        let secret = SigningKey::from_bytes(&seed);
        let key = hex::encode(secret.verifying_key().to_bytes());
        let sig = sign(&proto::device_payload(server, &key, kind, ts));
        let statement = Statement {
            user: user.to_owned(),
            key,
            kind: kind.to_owned(),
            ts,
            sig,
        };
        if !statement.holds(server) {
            return Err(Error::Identity);
        }
        Ok(Self { statement, secret })
    }

    /// The same key under another statement, true or not.
    #[cfg(all(test, feature = "testing"))]
    pub(crate) fn claiming(mut self, statement: Statement) -> Self {
        self.statement = statement;
        self
    }

    pub(crate) fn save(&self, out: &mut crate::blob::Writer) {
        out.bytes(self.secret.as_bytes());
        out.bytes(self.statement.user.as_bytes());
        out.bytes(self.statement.kind.as_bytes());
        out.num(self.statement.ts.cast_unsigned());
        out.bytes(self.statement.sig.as_bytes());
    }

    pub(crate) fn read(from: &mut crate::blob::Reader<'_>) -> Option<Self> {
        let secret = SigningKey::from_bytes(from.bytes()?.try_into().ok()?);
        Some(Self {
            statement: Statement {
                user: from.text()?.to_owned(),
                key: hex::encode(secret.verifying_key().to_bytes()),
                kind: from.text()?.to_owned(),
                ts: from.num()?.cast_signed(),
                sig: from.text()?.to_owned(),
            },
            secret,
        })
    }

    pub(crate) fn credential(&self) -> Result<CredentialWithKey> {
        Ok(CredentialWithKey {
            credential: self.statement.credential().ok_or(Error::Identity)?,
            signature_key: self.secret.verifying_key().to_bytes().to_vec().into(),
        })
    }

    /// A key package, for which the provider's shelf keeps the private half.
    pub(crate) fn package(&self, provider: &Provider, now: i64) -> Result<Vec<u8>> {
        let bundle = KeyPackage::builder()
            .key_package_lifetime(lifetime(now))
            .leaf_node_capabilities(capabilities())
            .mark_as_last_resort()
            .build(SUITE, provider, self, self.credential()?)
            .map_err(|_| Error::Library)?;
        crate::wire::pack(bundle.key_package())
    }
}

impl Signer for Device {
    fn sign(&self, payload: &[u8]) -> std::result::Result<Vec<u8>, SignerError> {
        Ok(self.secret.sign(payload).to_bytes().to_vec())
    }

    fn signature_scheme(&self) -> SignatureScheme {
        SignatureScheme::ED25519
    }
}

pub(crate) fn seconds(ms: i64) -> u64 {
    u64::try_from(ms / 1000).unwrap_or(0)
}

pub(crate) fn lifetime(now: i64) -> Lifetime {
    let now = seconds(now);
    Lifetime::init(
        now.saturating_sub(CLOCK_SLACK),
        now.saturating_add(PACKAGE_LIFE),
    )
}

/// What every leaf says it can do: this suite, the keepers' extension and
/// nothing else, the same for all.
pub(crate) fn capabilities() -> Capabilities {
    Capabilities::new(
        Some(&[ProtocolVersion::Mls10]),
        Some(&[SUITE]),
        Some(&[ExtensionType::Unknown(KEEPERS), ExtensionType::LastResort]),
        None,
        Some(&[CredentialType::Basic]),
    )
}

/// A key package somebody else handed in, and whose it is: looked at whole,
/// with its lifetime as of `now` (ms). For a server that is given one and
/// for a keeper who is to add it.
pub fn check_package(
    crypto: &impl OpenMlsCrypto,
    server: &str,
    package: &str,
    now: i64,
) -> Result<(KeyPackage, Statement)> {
    let bytes = unpack(package, MAX_PACKAGE).ok_or(Error::Invalid)?;
    let package: KeyPackageIn = exact(&bytes)?;
    let package = package
        .validate_with_lifetime_policy(
            crypto,
            ProtocolVersion::Mls10,
            LeafNodeLifetimePolicy::VerifyAt(seconds(now)),
        )
        .map_err(|_| Error::Invalid)?;
    let statement = sound_package(server, &package).ok_or(Error::Invalid)?;
    Ok((package, statement))
}

/// Whether a key package is one of ours, and whose.
pub(crate) fn sound_package(server: &str, package: &KeyPackage) -> Option<Statement> {
    let statement = Statement::of_leaf(package.leaf_node())?;
    (package.ciphersuite() == SUITE
        && package.last_resort()
        && package.extensions().iter().count() == 1
        && sound_leaf(package.leaf_node())
        && statement.holds(server))
    .then_some(statement)
}

/// Whether a leaf has nothing on it but what ours have: whatever else it
/// said, every member would keep and pass on.
pub(crate) fn sound_leaf(leaf: &LeafNode) -> bool {
    *leaf.capabilities() == capabilities() && leaf.extensions().iter().next().is_none()
}

/// The packages of somebody, each with whose it is: what a keeper is about
/// to let in. Those that do not hold, or are someone else's, are left out.
pub(crate) fn packages_of(
    crypto: &impl OpenMlsCrypto,
    server: &str,
    packages: &[Package],
    now: i64,
) -> Vec<(KeyPackage, Statement)> {
    packages
        .iter()
        .filter_map(|p| {
            let (package, by) = check_package(crypto, server, &p.package, now).ok()?;
            (by.user == p.user).then_some((package, by))
        })
        .collect()
}

pub(crate) const fn suite() -> Ciphersuite {
    Ciphersuite::MLS_128_MLKEM768X25519_AES256GCM_SHA384_Ed25519
}
