//! Shared harness for the static-publish tests: entities authored into **our
//! publisher** (`RootProjector` + `publish_writer`, the lib's exports), the
//! directory it writes, and that directory read back as the files a bucket
//! would serve. It restates none of the projection: until 2026-11-24 it built
//! its own trie and closure over a live peer, *"mirroring"* `publish`, so these
//! tests walked a layout our publisher might not write.
//!
//! Used by `published_root_walk.rs` (does the trust chain compose?) and
//! `registry_static_resolve.rs` (does it compose across a registry and two
//! domains?). Native only.

#![cfg(not(target_arch = "wasm32"))]
#![allow(dead_code)] // each test crate uses a different subset

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use std::path::{Path, PathBuf};

use entity_browser_rust::{
    crack_pointer, emit_registry, read_prior_head, write_entity, write_hash_pointer, BindingSpec,
    DirFetcher, RootProjector, SignedRootReport, REGISTRY_DEFAULT_TTL_MS,
};
use entity_crypto::{KeyType, Keypair};
use entity_entity::Entity;
use entity_hash::Hash;
use entity_peer::published_root::{ContentFetcher, PublishedRootClient};

/// Drive one awaited read or write to completion from a synchronous test, on a
/// runtime of its own. The stores here are in memory, so nothing pends for
/// long; an `Err` the future answers is the caller's to `expect`.
pub fn wait<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a test runtime")
        .block_on(future)
}

// ---------------------------------------------------------------------------
// What a static publish put on the bucket
// ---------------------------------------------------------------------------

/// The files a static origin serves. Deliberately split so a test can hand a
/// consumer one half and not the other:
///
/// - `blobs` — the `hash → bytes` content store. **Self-verifying**: a
///   consumer re-hashes, so the host cannot lie here.
/// - `pointers` — the `path → hash` index (our `.bin` pointer mirror). **Host
///   asserted**: nothing about it is signed, and a consumer that trusts it is
///   trusting the origin.
/// - `manifest` / `signature` — the signed root and its signature.
#[derive(Default, Clone)]
pub struct Origin {
    pub manifest: Vec<u8>,
    pub signature: Option<Vec<u8>>,
    /// Hex of the published-root hash this origin's signature targets.
    pub head_hex: String,
    pub blobs: BTreeMap<Hash, Vec<u8>>,
    pub pointers: BTreeMap<String, Hash>,
}

impl Origin {
    /// The authored bodies and the pointer mirror, without the trie closure:
    /// the projection before B14 (`publish_writer` alone), which nothing a
    /// signed root can be walked through.
    pub fn without_trie_nodes(&self, leaves: &BTreeSet<Hash>) -> Origin {
        let mut o = self.clone();
        o.blobs.retain(|h, _| leaves.contains(h));
        o
    }
}

// ---------------------------------------------------------------------------
// The publisher
// ---------------------------------------------------------------------------

pub struct Published {
    pub peer_id: String,
    pub pubkey: Vec<u8>,
    pub key_type: KeyType,
    /// What our publisher wrote, read back off the directory: authored leaves,
    /// the trie closure, the head, its signature and any hash-only body.
    pub full: Origin,
    /// Every authored leaf (not trie nodes) in this publish.
    pub leaf_hashes: BTreeSet<Hash>,
    pub seq: u64,
    /// `RootProjector::finish`'s own account of what it committed to.
    pub report: SignedRootReport,
}

impl Published {
    pub fn client<F: ContentFetcher>(&self, fetcher: F) -> PublishedRootClient<F> {
        PublishedRootClient::new(
            fetcher,
            self.pubkey.clone(),
            self.key_type,
            Some(self.peer_id.clone()),
        )
    }
}

/// What a test bound at a key: a body, or a second key for a body already
/// bound (the registry's by-name index).
enum Bound {
    Body(Entity),
    Hash(Hash),
}

/// A publisher **over our own emitter**. A test authors into it; each
/// [`Self::publish`] then does what `entity-browser publish` does with a
/// directory (`content_site::publish`): read the prior head, clean, build a
/// fresh [`RootProjector`] that continues the sequence, write every entity
/// through `publish_writer`, and `finish`. The [`Origin`] a test hands a
/// consumer is the directory read back, so the reader under test walks the
/// bytes we ship, not a restatement of them.
pub struct Publisher {
    seed: u8,
    /// The same identity the projector signs with, derived again from the seed
    /// (`Keypair` is not `Clone`): what lets a test sign registry bindings with
    /// the publishing key. The projector keeps its own copy private.
    keypair: Keypair,
    peer_id: String,
    /// The one directory every publish of this publisher goes to, so `seq` is
    /// carried the way the CLI carries it: across a clean, from the files.
    dir: tempfile::TempDir,
    bindings: RefCell<BTreeMap<String, Bound>>,
    /// Bodies reachable by hash only (`RootProjector::put_only`).
    hash_only: RefCell<BTreeMap<Hash, Entity>>,
}

impl Publisher {
    pub fn new(seed: u8) -> Self {
        let keypair = Keypair::from_seed([seed; 32]);
        let peer_id = RootProjector::new(Keypair::from_seed([seed; 32]))
            .expect("publisher projector builds")
            .peer_id()
            .to_string();
        Self {
            seed,
            keypair,
            peer_id,
            dir: tempfile::tempdir().expect("a publish directory"),
            bindings: RefCell::new(BTreeMap::new()),
            hash_only: RefCell::new(BTreeMap::new()),
        }
    }

    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    pub fn keypair(&self) -> &Keypair {
        &self.keypair
    }

    /// Store an entity without binding it to a path — content reachable by
    /// hash only (identity entities, which are resolved from a signature's
    /// `signer` field rather than from a path).
    pub fn put(&self, entity: Entity) -> Hash {
        let h = entity.content_hash;
        self.hash_only.borrow_mut().insert(h, entity);
        h
    }

    /// Author an entity at a peer-relative key. The key is what a consumer
    /// passes to `PublishedRootClient::resolve`.
    pub fn bind(&self, rel_key: &str, entity: Entity) -> Hash {
        let hash = entity.content_hash;
        self.bindings.borrow_mut().insert(rel_key.to_string(), Bound::Body(entity));
        hash
    }

    /// Bind a hash already bound as a body under another key.
    pub fn bind_hash(&self, rel_key: &str, hash: Hash) {
        self.bindings.borrow_mut().insert(rel_key.to_string(), Bound::Hash(hash));
    }

    /// Publish everything authored so far into this publisher's directory and
    /// read the result back.
    pub fn publish(&self) -> Published {
        let base = self.dir.path();
        // Read before the clean, as `content_site::publish` does: the head is
        // in what the clean deletes.
        let prior = read_prior_head(base, &self.peer_id).expect("the prior head reads");
        for entry in std::fs::read_dir(base).expect("the publish directory lists") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                std::fs::remove_dir_all(&path).expect("clean");
            } else {
                std::fs::remove_file(&path).expect("clean");
            }
        }

        let mut root = RootProjector::new(Keypair::from_seed([self.seed; 32]))
            .expect("publisher projector builds");
        if let Some(prior) = &prior {
            root.adopt_prior_head_bytes(prior).expect("the prior head is ours");
        }
        for entity in self.hash_only.borrow().values() {
            root.put_only(entity);
        }
        let bindings = self.bindings.borrow();
        let mut leaf_hashes = BTreeSet::new();
        // Bodies first, so a second key names a body the projector holds.
        for (key, bound) in bindings.iter() {
            if let Bound::Body(entity) = bound {
                write_entity(base, &self.peer_id, key, entity, Some(&mut root))
                    .expect("the body writes");
                leaf_hashes.insert(entity.content_hash);
            }
        }
        for (key, bound) in bindings.iter() {
            if let Bound::Hash(hash) = bound {
                write_hash_pointer(base, &self.peer_id, key, hash).expect("the pointer writes");
                root.record_hash(&self.peer_id, key, *hash);
                leaf_hashes.insert(*hash);
            }
        }
        let report = root.finish(base).expect("the signed root publishes");
        let expected = bindings.iter().map(|(key, bound)| {
            let want = match bound {
                Bound::Body(e) => e.content_hash,
                Bound::Hash(h) => *h,
            };
            (key.clone(), want)
        });
        let published = read_published(base, &self.keypair, report, leaf_hashes, expected);
        assert_eq!(published.peer_id, self.peer_id, "the projector signs as this publisher");
        published
    }
}

/// A directory our publisher wrote, read back — after checking that it walks
/// through the fetcher `publish --verify` uses, and that each `(key, hash)` in
/// `expected` resolves from it to that hash.
fn read_published(
    base: &Path,
    keypair: &Keypair,
    report: SignedRootReport,
    leaf_hashes: BTreeSet<Hash>,
    expected: impl IntoIterator<Item = (String, Hash)>,
) -> Published {
    let peer_id = keypair.peer_id().to_string();
    let full = Origin::read(base, &peer_id, &report.head_hex);
    let seq = report.seq;
    let published = Published {
        peer_id: peer_id.clone(),
        pubkey: keypair.public_key_bytes().to_vec(),
        key_type: keypair.key_type(),
        full,
        leaf_hashes,
        seq,
        report,
    };

    let client = published.client(DirFetcher::new(base, &peer_id));
    let root_seen = client.fetch_root().expect("the published directory verifies");
    assert_eq!(root_seen.seq, published.seq, "the directory serves the head just published");
    for (key, want) in expected {
        let got = client
            .resolve(&key)
            .unwrap_or_else(|e| panic!("{key} resolves from the directory: {e}"))
            .unwrap_or_else(|| panic!("{key} is in the published directory"));
        assert_eq!(got.content_hash, want, "{key} resolves to what was bound");
    }
    published
}

// ---------------------------------------------------------------------------
// A registry, through our registry emitter
// ---------------------------------------------------------------------------

/// A static registry exactly as `entity-browser registry` writes it.
pub struct PublishedRegistry {
    pub published: Published,
    /// Normalized name → the hash of the binding issued for it.
    pub bindings: BTreeMap<String, Hash>,
}

impl PublishedRegistry {
    pub fn binding(&self, name: &str) -> Hash {
        self.bindings[name]
    }
}

/// Issue `name → peer-id` for each pair through `emit_registry`, with the
/// default TTL and the wall clock (the resolver checks `issued_at + ttl`
/// against `now_ms()`), each binding advertising `https://{name}` as its origin
/// (arch D10: the emitter refuses a binding with none).
pub fn publish_registry(seed: u8, names: &[(&str, &str)]) -> PublishedRegistry {
    let dir = tempfile::tempdir().expect("a registry directory");
    let specs: Vec<BindingSpec> = names
        .iter()
        .map(|(name, peer)| BindingSpec {
            name: name.to_string(),
            target_peer_id: peer.to_string(),
            origin: Some(format!("https://{name}")),
        })
        .collect();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock after 1970")
        .as_millis() as u64;
    let report = emit_registry(
        dir.path(),
        Keypair::from_seed([seed; 32]),
        &specs,
        REGISTRY_DEFAULT_TTL_MS,
        now_ms,
    )
    .expect("the registry emits");
    let keypair = Keypair::from_seed([seed; 32]);
    let rid = report.registry_peer_id.clone();
    let bindings: BTreeMap<String, Hash> =
        report.bindings.iter().map(|b| (b.name.clone(), b.binding_hash)).collect();
    // Each by-name key resolves, from the signed root, to its binding.
    let expected: Vec<(String, Hash)> = bindings
        .iter()
        .map(|(name, h)| {
            let key = entity_registry::by_name_pointer_path(&rid, name);
            let rel = key.strip_prefix(&format!("/{rid}/")).expect("peer-qualified").to_string();
            (rel, *h)
        })
        .collect();
    let leaves = bindings.values().copied().collect();
    let published = read_published(dir.path(), &keypair, report.root, leaves, expected);
    assert_eq!(published.peer_id, rid, "the registry is published under its own key");
    PublishedRegistry { published, bindings }
}

impl Origin {
    /// The files `RootProjector::finish` and `publish_writer` wrote under
    /// `base` for `peer_id`, as an origin a test can serve or tamper with. The
    /// manifest and signature come through [`DirFetcher`]; the blobs are
    /// `content/{aa}/{bb}/{hex}`; the pointers are every `{peer_id}/….bin`.
    pub fn read(base: &Path, peer_id: &str, head_hex: &str) -> Origin {
        let fetcher = DirFetcher::new(base, peer_id);
        let head = hash_from_hex(head_hex);
        let mut origin = Origin {
            manifest: fetcher.manifest().expect("the manifest reads"),
            signature: fetcher.signature_for(&head).expect("the signature reads"),
            head_hex: head_hex.to_string(),
            ..Default::default()
        };
        for path in files_under(&base.join("content")) {
            let name = path.file_name().and_then(|n| n.to_str()).expect("a hex file name");
            let hash = hash_from_hex(name);
            origin.blobs.insert(hash, std::fs::read(&path).expect("a blob reads"));
        }
        let peer_root = base.join(peer_id);
        for path in files_under(&peer_root) {
            let rel = path.strip_prefix(&peer_root).expect("under the peer root");
            let Some(key) = rel.to_str().and_then(|r| r.strip_suffix(".bin")) else { continue };
            let bytes = std::fs::read(&path).expect("a pointer reads");
            let hash = crack_pointer(&bytes).expect("a .bin is a system/hash pointer");
            origin.pointers.insert(format!("/{peer_id}/{key}"), hash);
        }
        origin
    }
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for entry in entries {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out
}

fn hash_from_hex(hex: &str) -> Hash {
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect();
    Hash::from_bytes(&bytes).expect("a hash")
}

// ---------------------------------------------------------------------------
// Consumers
// ---------------------------------------------------------------------------

/// The fetch log, shared with the test after the fetcher is moved into the
/// client. `PublishedRootClient` owns its fetcher and exposes no accessor, so
/// the handle has to be taken before construction.
#[derive(Clone, Default)]
pub struct AskLog(pub Arc<Mutex<Vec<String>>>);

impl AskLog {
    /// Every distinct hash the consumer fetched — the closure a static publish
    /// must project.
    pub fn closure(&self) -> BTreeSet<String> {
        self.0.lock().unwrap().iter().cloned().collect()
    }
}

/// A [`ContentFetcher`] over an [`Origin`] that records every hash requested.
pub struct RecordingFetcher {
    pub origin: Origin,
    asked: AskLog,
    /// `(requested hash, bytes_to_serve_instead)` — the substitution arm.
    substitute: Option<(Hash, Vec<u8>)>,
}

impl RecordingFetcher {
    pub fn new(origin: Origin) -> Self {
        Self { origin, asked: AskLog::default(), substitute: None }
    }

    /// A hostile origin that answers a request for `victim` with somebody
    /// else's well-formed bytes. Sharper than corrupting a byte: the served
    /// body decodes cleanly, so **only the hash recompute** can catch it.
    pub fn substituting(origin: Origin, victim: Hash, instead: Vec<u8>) -> Self {
        Self { origin, asked: AskLog::default(), substitute: Some((victim, instead)) }
    }

    pub fn log(&self) -> AskLog {
        self.asked.clone()
    }
}

impl ContentFetcher for RecordingFetcher {
    fn manifest(&self) -> Result<Vec<u8>, String> {
        Ok(self.origin.manifest.clone())
    }

    fn content(&self, hash: &Hash) -> Result<Vec<u8>, String> {
        self.asked.0.lock().unwrap().push(hash.to_hex());
        if let Some((victim, instead)) = &self.substitute {
            if victim == hash {
                return Ok(instead.clone());
            }
        }
        self.origin
            .blobs
            .get(hash)
            .cloned()
            .ok_or_else(|| format!("404 {}", hash.to_hex()))
    }

    fn signature_for(&self, _target: &Hash) -> Result<Option<Vec<u8>>, String> {
        Ok(self.origin.signature.clone())
    }
}

/// One authored body, encoded the way a page is.
pub fn text_body(text: &str) -> Vec<u8> {
    entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
        entity_ecf::text("body"),
        entity_ecf::text(text),
    )]))
}
