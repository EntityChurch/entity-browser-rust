//! **The system seed is kept by the same contract as everything else** (`B-160`).
//!
//! The primary's identity is a 32-byte seed, and its IndexedDB database
//! (`entity-peer-{id}`) is named from it. The seed lived only in `localStorage`,
//! which Firefox writes to disk **lazily**: a crash soon after a first boot kept
//! the database and lost the seed, and the next boot minted a new identity and
//! orphaned the old one. Measured by
//! `a_tab_killed_after_its_first_boot_comes_back_as_the_same_peer`.
//!
//! So the seed gets a second home: [`KEEP_DB`], written in a **strict** IndexedDB
//! transaction that commits before the peer is built. `localStorage` stays the
//! fast synchronous read that `system_seed` serves everyone else from.
//!
//! - **Kept only:** `localStorage` was lost, so it is restored, and the boot is
//!   warm (an existing database must not be seeded with defaults).
//! - **Local only** (a profile from before this): it is kept.
//! - **Neither:** a seed is minted and kept by `add`, which fails if another tab
//!   kept one first, so two fresh tabs cannot mint two identities.
//! - **Both, and they differ:** the one whose database exists wins. If both or
//!   neither exist, the kept one wins, because it is the one written strictly.
//!   The loser is logged, never silently dropped.
//!
//! A local await on the boot path, not a network one (`D23`), bounded by
//! [`SETTLE_BUDGET_MS`]: past it, or on any IndexedDB failure, boot proceeds on
//! `localStorage` alone, as before.
//!
//! **The created peers' key vault is kept here too** (`B-162`, the same defect
//! one drawer over: a crash right after *create* kept the new peer's database
//! and lost its key, and the peer was gone). The vault is a whole
//! `entity_peers` string under [`VAULT_KEY`], with a **generation** that every
//! vault write bumps in `localStorage` beside it. At boot the higher generation
//! wins whole ([`decide_vault`]): a kept copy ahead of `localStorage` is a
//! create the lazy write lost, and a `localStorage` ahead of the keep is a write
//! whose keep had not committed — including a delete, which therefore cannot
//! come back.

/// The database the seed is kept in. Not `entity-peer-*`: it is not a peer.
pub const KEEP_DB: &str = "entity-identity";
/// The object store, and the key the system peer's seed is kept under.
pub const KEEP_STORE: &str = "seeds";
pub const SYSTEM_KEY: &str = "system";
/// The key the created peers' vault is kept under, as `"{generation}\n{vault}"`.
pub const VAULT_KEY: &str = "vault";
/// How long boot waits for the keep before proceeding without it.
pub const SETTLE_BUDGET_MS: u32 = 3_000;

/// What the boot does, given the two copies it found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settle {
    /// They agree. Nothing to write.
    Agree([u8; 32]),
    /// Only the keep has it: `localStorage` was lost. Restore it. Warm.
    RestoreLocal([u8; 32]),
    /// Only `localStorage` has it, or neither does (`None`: mint one). Keep it.
    Keep(Option<[u8; 32]>),
    /// They differ. `winner` is used, the keep is rewritten if it lost, and
    /// `loser` is reported.
    Conflict { winner: [u8; 32], loser: [u8; 32], keep_lost: bool },
}

/// The decision, apart from IndexedDB. `db_exists` answers whether a seed's
/// `entity-peer-*` database is on disk: `None` when it cannot be asked
/// (`indexedDB.databases` is missing), which then counts as not known.
pub fn decide(
    local: Option<[u8; 32]>,
    kept: Option<[u8; 32]>,
    db_exists: impl Fn(&[u8; 32]) -> Option<bool>,
) -> Settle {
    match (local, kept) {
        (Some(l), Some(k)) if l == k => Settle::Agree(k),
        (None, Some(k)) => Settle::RestoreLocal(k),
        (local, None) => Settle::Keep(local),
        (Some(l), Some(k)) => {
            let local_only = db_exists(&l) == Some(true) && db_exists(&k) != Some(true);
            if local_only {
                Settle::Conflict { winner: l, loser: k, keep_lost: true }
            } else {
                Settle::Conflict { winner: k, loser: l, keep_lost: false }
            }
        }
    }
}

/// What boot does with the vault, given `localStorage`'s `(generation, vault)`
/// and the kept one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultSettle {
    /// Nothing to write.
    Agree,
    /// The keep is ahead, or `localStorage` was lost: restore it from the keep.
    RestoreLocal { generation: u64, vault: String },
    /// `localStorage` is ahead, or there is no keep yet: keep it.
    Keep,
}

/// The vault decision, apart from IndexedDB. A missing `localStorage`
/// generation is `0` (a profile from before the keep). At an equal generation
/// with different bytes the strictly-written keep wins.
pub fn decide_vault(local: (u64, &str), kept: Option<(u64, &str)>) -> VaultSettle {
    match kept {
        None => VaultSettle::Keep,
        Some((g, v)) if g == local.0 && v == local.1 => VaultSettle::Agree,
        Some((g, _)) if g < local.0 => VaultSettle::Keep,
        Some((g, v)) => VaultSettle::RestoreLocal { generation: g, vault: v.to_string() },
    }
}

/// `"{generation}\n{vault}"`, the kept record's shape.
pub fn encode_vault(generation: u64, vault: &str) -> String {
    format!("{generation}\n{vault}")
}

pub fn decode_vault(record: &str) -> Option<(u64, &str)> {
    let (g, v) = record.split_once('\n').unwrap_or((record, ""));
    Some((g.parse().ok()?, v))
}

#[cfg(target_arch = "wasm32")]
pub(super) mod wasm {
    use super::*;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;

    use crate::base::vault_codec;
    use entity_crypto::Keypair;

    /// The seed this boot settled on, and whether it existed before this boot.
    /// `None` when the keep could not be reached, so `system_seed` falls back to
    /// `localStorage` alone.
    pub async fn settle(local: Option<[u8; 32]>) -> Option<([u8; 32], bool)> {
        bounded(settle_inner(local), "the seed").await
    }

    /// ⛔ **B-162, at boot, before anything reads the vault:** `local` is
    /// `localStorage`'s `(generation, vault)`. Returns what `localStorage`
    /// must be rewritten to, if anything; keeps `local` when it is ahead.
    pub async fn settle_vault(local: (u64, String)) -> Option<(u64, String)> {
        bounded(settle_vault_inner(local), "the peer vault").await.flatten()
    }

    async fn settle_vault_inner(local: (u64, String)) -> Result<Option<(u64, String)>, String> {
        let idb = indexed_db().ok_or("no indexedDB")?;
        let db = open(&idb).await?;
        let record = read_str(&db, VAULT_KEY).await?;
        let kept = record.as_deref().and_then(decode_vault);
        let out = match decide_vault((local.0, &local.1), kept) {
            VaultSettle::Agree => None,
            VaultSettle::Keep => {
                write_str(&db, VAULT_KEY, &encode_vault(local.0, &local.1), true).await?;
                None
            }
            VaultSettle::RestoreLocal { generation, vault } => {
                tracing::warn!(
                    local_generation = local.0,
                    kept_generation = generation,
                    "identity keep: localStorage's peer vault is behind the keep (B-162); restored from the keep"
                );
                Some((generation, vault))
            }
        };
        let _ = call(&db, "close", &[]);
        Ok(out)
    }

    /// Keep the vault, by a strict commit. `snapshot` is read **when the
    /// transaction is created**, so of two writes in flight the one created last
    /// commits last and holds the newest vault.
    pub async fn keep_vault(snapshot: impl FnOnce() -> (u64, String)) -> Result<(), String> {
        let idb = indexed_db().ok_or("no indexedDB")?;
        let db = open(&idb).await?;
        let (generation, vault) = snapshot();
        let out = write_str(&db, VAULT_KEY, &encode_vault(generation, &vault), true).await;
        let _ = call(&db, "close", &[]);
        out
    }

    /// Race `work` against [`SETTLE_BUDGET_MS`]; `None` (logged) past it or on
    /// an error, so boot proceeds on `localStorage` alone.
    async fn bounded<T>(work: impl std::future::Future<Output = Result<T, String>>, what: &str) -> Option<T> {
        use std::future::Future;
        use std::task::Poll;
        let mut work = Box::pin(work);
        let mut timer = Box::pin(sleep(SETTLE_BUDGET_MS));
        let raced = std::future::poll_fn(move |cx| match work.as_mut().poll(cx) {
            Poll::Ready(r) => Poll::Ready(Some(r)),
            Poll::Pending => timer.as_mut().poll(cx).map(|()| None),
        })
        .await;
        match raced {
            Some(Ok(found)) => Some(found),
            Some(Err(e)) => {
                tracing::warn!(error = %e, what, "identity keep: unavailable; in localStorage only this boot");
                None
            }
            None => {
                tracing::warn!(budget_ms = SETTLE_BUDGET_MS, what, "identity keep: timed out; in localStorage only this boot");
                None
            }
        }
    }

    async fn settle_inner(local: Option<[u8; 32]>) -> Result<([u8; 32], bool), String> {
        let idb = indexed_db().ok_or("no indexedDB")?;
        let db = open(&idb).await?;
        let kept = read(&db).await?;
        let names = database_names(&idb).await;
        let exists = |seed: &[u8; 32]| {
            let name = crate::adapters::entity::peers::idb_name(&Keypair::from_seed(*seed).peer_id().to_string());
            names.as_ref().map(|n| n.iter().any(|x| *x == name))
        };
        let out = match decide(local, kept, exists) {
            Settle::Agree(seed) => (seed, true),
            Settle::RestoreLocal(seed) => {
                tracing::warn!(
                    peer_id = %Keypair::from_seed(seed).peer_id(),
                    "identity keep: localStorage had lost the seed (B-160); restored from the keep"
                );
                (seed, true)
            }
            Settle::Keep(local) => {
                let candidate = local.unwrap_or_else(|| Keypair::generate().secret_key_bytes());
                // `add` refuses if another tab kept one first; either way the
                // keep is then the answer.
                let _ = write(&db, &candidate, false).await;
                let seed = read(&db).await?.ok_or("the keep did not hold a seed after add")?;
                (seed, local == Some(seed))
            }
            Settle::Conflict { winner, loser, keep_lost } => {
                tracing::error!(
                    using = %Keypair::from_seed(winner).peer_id(),
                    not_using = %Keypair::from_seed(loser).peer_id(),
                    "identity keep: localStorage and the keep name DIFFERENT identities; the other's database is left untouched"
                );
                if keep_lost {
                    write(&db, &winner, true).await?;
                }
                (winner, true)
            }
        };
        let _ = call(&db, "close", &[]);
        Ok(out)
    }

    fn indexed_db() -> Option<js_sys::Object> {
        let idb = js_sys::Reflect::get(&js_sys::global(), &"indexedDB".into()).ok()?;
        if idb.is_undefined() || idb.is_null() {
            return None;
        }
        idb.dyn_into().ok()
    }

    fn call(target: &JsValue, method: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let f: js_sys::Function = js_sys::Reflect::get(target, &method.into())
            .map_err(|e| format!("{method}: {e:?}"))?
            .dyn_into()
            .map_err(|_| format!("{method} is not a function"))?;
        let arr: js_sys::Array = args.iter().collect();
        f.apply(target, &arr).map_err(|e| format!("{method}: {e:?}"))
    }

    /// Await an `IDBRequest` (or anything with `onsuccess`/`onerror`), resolving
    /// to its `result`. The closures live in this frame until it fires, never
    /// `forget()`ed. `onblocked` settles it as an error; `upgrade` also wires
    /// `onupgradeneeded` to [`upgrade_static`], for the `open` request.
    async fn request(req: &JsValue, upgrade: bool) -> Result<JsValue, String> {
        let mut slots: Vec<Closure<dyn FnMut(JsValue)>> = Vec::new();
        let promise = js_sys::Promise::new(&mut |resolve, reject| {
            let r = req.clone();
            let ok = Closure::wrap(Box::new(move |_e: JsValue| {
                let result = js_sys::Reflect::get(&r, &"result".into()).unwrap_or(JsValue::UNDEFINED);
                let _ = resolve.call1(&JsValue::NULL, &result);
            }) as Box<dyn FnMut(JsValue)>);
            let r = req.clone();
            let err = Closure::wrap(Box::new(move |_e: JsValue| {
                let error = js_sys::Reflect::get(&r, &"error".into()).unwrap_or(JsValue::NULL);
                let _ = reject.call1(&JsValue::NULL, &error);
            }) as Box<dyn FnMut(JsValue)>);
            let _ = js_sys::Reflect::set(req, &"onsuccess".into(), ok.as_ref().unchecked_ref());
            let _ = js_sys::Reflect::set(req, &"onerror".into(), err.as_ref().unchecked_ref());
            let _ = js_sys::Reflect::set(req, &"onblocked".into(), err.as_ref().unchecked_ref());
            slots.push(ok);
            slots.push(err);
        });
        if upgrade {
            let r = req.clone();
            let up = Closure::wrap(Box::new(move |_e: JsValue| {
                let db = js_sys::Reflect::get(&r, &"result".into()).unwrap_or(JsValue::NULL);
                upgrade_static(&db);
            }) as Box<dyn FnMut(JsValue)>);
            let _ = js_sys::Reflect::set(req, &"onupgradeneeded".into(), up.as_ref().unchecked_ref());
            slots.push(up);
        }
        let out = JsFuture::from(promise).await;
        drop(slots);
        out.map_err(|e| describe(&e))
    }

    fn upgrade_static(db: &JsValue) {
        let names = js_sys::Reflect::get(db, &"objectStoreNames".into()).unwrap_or(JsValue::NULL);
        let has = call(&names, "contains", &[KEEP_STORE.into()]).map(|v| v.is_truthy()).unwrap_or(false);
        if !has {
            if let Err(e) = call(db, "createObjectStore", &[KEEP_STORE.into()]) {
                tracing::warn!(error = %e, "identity keep: could not create its store");
            }
        }
    }

    fn describe(e: &JsValue) -> String {
        js_sys::Reflect::get(e, &"name".into())
            .ok()
            .and_then(|n| n.as_string())
            .unwrap_or_else(|| format!("{e:?}"))
    }

    async fn open(idb: &js_sys::Object) -> Result<JsValue, String> {
        let req = call(idb, "open", &[KEEP_DB.into(), JsValue::from_f64(1.0)])?;
        request(&req, true).await
    }

    fn store(db: &JsValue, mode: &str) -> Result<(JsValue, JsValue), String> {
        let tx = if mode == "readwrite" {
            let opts = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&opts, &"durability".into(), &"strict".into());
            call(db, "transaction", &[KEEP_STORE.into(), mode.into(), opts.into()])?
        } else {
            call(db, "transaction", &[KEEP_STORE.into(), mode.into()])?
        };
        let store = call(&tx, "objectStore", &[KEEP_STORE.into()])?;
        Ok((tx, store))
    }

    async fn read(db: &JsValue) -> Result<Option<[u8; 32]>, String> {
        Ok(read_str(db, SYSTEM_KEY).await?.and_then(|hex| vault_codec::hex_to_seed(&hex)))
    }

    async fn read_str(db: &JsValue, key: &str) -> Result<Option<String>, String> {
        let (_tx, store) = store(db, "readonly")?;
        let req = call(&store, "get", &[key.into()])?;
        Ok(request(&req, false).await?.as_string())
    }

    /// `add` (refuses an existing key) or `put` (overwrites), awaited to the
    /// transaction's **commit**, not the request's success: a strict commit is
    /// what puts it on disk.
    async fn write(db: &JsValue, seed: &[u8; 32], overwrite: bool) -> Result<(), String> {
        write_str(db, SYSTEM_KEY, &vault_codec::seed_to_hex(seed), overwrite).await
    }

    async fn write_str(db: &JsValue, key: &str, value: &str, overwrite: bool) -> Result<(), String> {
        let (tx, store) = store(db, "readwrite")?;
        let value: JsValue = value.into();
        call(&store, if overwrite { "put" } else { "add" }, &[value, key.into()])?;
        let mut slots: Vec<Closure<dyn FnMut(JsValue)>> = Vec::new();
        let promise = js_sys::Promise::new(&mut |resolve, reject| {
            let done = Closure::wrap(Box::new(move |_e: JsValue| {
                let _ = resolve.call0(&JsValue::NULL);
            }) as Box<dyn FnMut(JsValue)>);
            let t = tx.clone();
            let failed = Closure::wrap(Box::new(move |_e: JsValue| {
                let error = js_sys::Reflect::get(&t, &"error".into()).unwrap_or(JsValue::NULL);
                let _ = reject.call1(&JsValue::NULL, &error);
            }) as Box<dyn FnMut(JsValue)>);
            let _ = js_sys::Reflect::set(&tx, &"oncomplete".into(), done.as_ref().unchecked_ref());
            let _ = js_sys::Reflect::set(&tx, &"onabort".into(), failed.as_ref().unchecked_ref());
            let _ = js_sys::Reflect::set(&tx, &"onerror".into(), failed.as_ref().unchecked_ref());
            slots.push(done);
            slots.push(failed);
        });
        let out = JsFuture::from(promise).await;
        drop(slots);
        out.map(|_| ()).map_err(|e| describe(&e))
    }

    /// Every database name on this origin, or `None` where it cannot be asked.
    async fn database_names(idb: &js_sys::Object) -> Option<Vec<String>> {
        let promise: js_sys::Promise = call(idb, "databases", &[]).ok()?.dyn_into().ok()?;
        let list: js_sys::Array = JsFuture::from(promise).await.ok()?.dyn_into().ok()?;
        Some(
            list.iter()
                .filter_map(|d| js_sys::Reflect::get(&d, &"name".into()).ok()?.as_string())
                .collect(),
        )
    }

    async fn sleep(ms: u32) {
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            if let Some(w) = web_sys::window() {
                let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(resolve.unchecked_ref(), ms as i32);
            }
        });
        let _ = JsFuture::from(promise).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [u8; 32] = [1; 32];
    const B: [u8; 32] = [2; 32];

    fn none(_: &[u8; 32]) -> Option<bool> {
        None
    }

    #[test]
    fn a_seed_kept_but_lost_from_local_storage_is_restored_not_reminted() {
        assert_eq!(decide(None, Some(A), none), Settle::RestoreLocal(A));
    }

    #[test]
    fn a_profile_from_before_the_keep_is_kept_as_it_is() {
        assert_eq!(decide(Some(A), None, none), Settle::Keep(Some(A)));
        assert_eq!(decide(None, None, none), Settle::Keep(None));
        assert_eq!(decide(Some(A), Some(A), none), Settle::Agree(A));
    }

    #[test]
    fn two_different_seeds_go_to_the_one_whose_database_exists() {
        let only_b = |s: &[u8; 32]| Some(*s == B);
        assert_eq!(
            decide(Some(B), Some(A), only_b),
            Settle::Conflict { winner: B, loser: A, keep_lost: true }
        );
        // Both, neither, or unknown: the strictly-written keep wins.
        let both = |_: &[u8; 32]| Some(true);
        assert_eq!(
            decide(Some(B), Some(A), both),
            Settle::Conflict { winner: A, loser: B, keep_lost: false }
        );
        assert_eq!(
            decide(Some(B), Some(A), none),
            Settle::Conflict { winner: A, loser: B, keep_lost: false }
        );
    }

    #[test]
    fn a_vault_the_crash_rolled_back_is_restored_from_the_keep() {
        // B-162: the create's keep committed (generation 3); localStorage
        // came back at 2, or lost entirely (0, "").
        let kept = encode_vault(3, "v2\nnew");
        let k = decode_vault(&kept);
        let want = VaultSettle::RestoreLocal { generation: 3, vault: "v2\nnew".into() };
        assert_eq!(decide_vault((2, "v2\nold"), k), want);
        assert_eq!(decide_vault((0, ""), k), want);
    }

    #[test]
    fn a_local_vault_ahead_of_the_keep_wins_so_a_delete_cannot_come_back() {
        // localStorage removed a peer (generation 4); the keep's write of it
        // had not committed (3, still holding the peer).
        assert_eq!(decide_vault((4, "v2"), decode_vault("3\nv2\npeer")), VaultSettle::Keep);
        // A profile from before the keep: kept as it is.
        assert_eq!(decide_vault((0, "v2\npeer"), None), VaultSettle::Keep);
        assert_eq!(decide_vault((5, "v2\npeer"), decode_vault("5\nv2\npeer")), VaultSettle::Agree);
        // Equal generations that differ: the strictly-written keep.
        assert_eq!(
            decide_vault((5, "v2\nlocal"), decode_vault("5\nv2\nkept")),
            VaultSettle::RestoreLocal { generation: 5, vault: "v2\nkept".into() }
        );
    }

    #[test]
    fn the_kept_record_round_trips_and_a_malformed_one_is_absent() {
        assert_eq!(decode_vault(&encode_vault(7, "v2\na|b\nc")), Some((7, "v2\na|b\nc")));
        assert_eq!(decode_vault(&encode_vault(0, "")), Some((0, "")));
        assert_eq!(decode_vault("x\nv2"), None);
    }
}
