//! **The one road from a window to a verb.**
//!
//! A verb (rename, delete, share, keep, sync) is written once, outside the window, as
//! `async fn(&DispatchHandle, …) -> Result<…>` in the package that owns the data, with its guards
//! inside it, so B and a native test run the same body. A window decodes its event, calls the verb
//! through [`act`], and turns the outcome into what it says. `tools/window-logic-lint.py` fails a
//! window that spawns, takes a writer or dispatch handle, or writes for itself — and an `act` whose
//! verb is not a call into `crate::domain` or a member package: `act(pkg::verb(&d, …), done)`, a
//! name bound to such a call, or `async move { pkg::verb(&d, …).await }` with nothing else inside.
//!
//! [`act`] runs on the host's spawner (`writer_handle::run_local`), so it needs no
//! `cfg(target_arch)`: the page spawns on wasm, and a native test runs it on the deferred queue
//! or inline.

use std::future::Future;

/// Run `verb`, then hand its outcome to `done` — on the page's runtime in the browser, on the
/// host's installed spawner natively.
pub fn act<T: 'static>(verb: impl Future<Output = T> + 'static, done: impl FnOnce(T) + 'static) {
    crate::adapters::entity::writer_handle::run_local(async move { done(verb.await) });
}

#[cfg(test)]
mod tests {
    use super::act;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn act_hands_the_verbs_outcome_to_done() {
        let seen = Rc::new(Cell::new(None));
        let into = seen.clone();
        act(async { Ok::<u8, String>(7) }, move |r| into.set(r.ok()));
        assert_eq!(seen.get(), Some(7));
    }
}
