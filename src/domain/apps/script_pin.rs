//! Pin a payload's own scripts by hash — the conformant `script-src` floor of
//! `PROPOSAL-APP-CONVENTION-APPLICATION` **DRAFT 3, amendment 1**.
//!
//! ## Why this module exists
//!
//! §5.1 first bound the `eval` capability to the CSP token `'unsafe-eval'`.
//! **Amendment 1 (2026-11-03) widened it to the capability rather than the
//! spelling:**
//!
//! > `eval` is **any** script source that runs code the release does not
//! > contain: `'unsafe-eval'`, unpinned `'unsafe-inline'`, or a `blob:` /
//! > `data:` script source. … **The conformant floor admits the release's own
//! > scripts by hash.** Code the release ships is format; code a payload
//! > assembles is `eval`.
//!
//! Our floor was `script-src 'unsafe-inline' blob:`, so **it provided `eval` to
//! every app while refusing `'unsafe-eval'` by name** — a refusal that reads as
//! a boundary and is not one. We reported the hole (`A-109`, about the
//! AudioWorklet half); arch ruled the defect theirs and amended the draft. This
//! module is the other half of the repair: the host can compute what the
//! payload ships, because it holds the payload.
//!
//! ## The rule, and it is not ours
//!
//! A CSP `'sha256-…'` source matches an inline `<script>` whose **body** — the
//! exact text between the tags, as the HTML parser sees it — hashes to that
//! digest. So:
//!
//! 1. **Newlines are normalised first** (`\r\n` and lone `\r` → `\n`). The HTML
//!    input stream is normalised before tokenizing, so the text a browser
//!    hashes never contains `\r`. A hash over un-normalised bytes matches
//!    nothing, silently, in a document that looks identical.
//! 2. **A comment is not markup.** `<!-- <script>…</script> -->` contributes no
//!    script, and a scanner that does not skip comments both invents a hash and
//!    loses the real end tag.
//! 3. **A script's body is raw text up to the first `</script`** — that is the
//!    tokenizer's rule, so a `"</script>"` inside a JS string ends the element
//!    in the browser too. `entity-apps`' build refuses to inline a body
//!    containing one (`build.py`, *"write it `<\/script`"*), which is why the
//!    corpus has none.
//! 4. **A `<script src=…>` is not pinnable by this mechanism** and is not
//!    hashed. The corpus has zero (a bundle is one inlined document) and a
//!    relative `src` could not load in an opaque origin anyway — so a pinned
//!    policy refusing it costs nothing that works today.
//! 5. **Every other `<script>` is hashed, including a data block**
//!    (`type="application/json"`). An extra hash in the list grants nothing: it
//!    matches only bytes the payload already contains.
//!
//! ## ⭐ Validated against a second implementation, on the shipped corpus
//!
//! `entity-apps` already hash-pins nine bundles itself (`build.py`'s
//! `lockdown()`, for the apps that open a stranger's document), and those nine
//! run in our deployment today. So the rule has an independent oracle, and it
//! was checked before this module was written: over
//! `calculator` `code-editor` `diagram` `doc-converter` `pdf-tools`
//! `photo-editor` `slides` `spreadsheets` `wordsmith`, built at `entity-apps`
//! master `3b3b9a7f`, **the 225 hashes this rule produces are set-identical to
//! the 225 in their own policies** — two implementations, two languages, no
//! shared code. [`the_extraction_rule_agrees_with_the_publishers_own_lockdown`]
//! keeps a per-shape vector of the cases that validation covered.
//!
//! ## What a hash list cannot cover, measured over the same 52 bundles
//!
//! | construct | in the corpus | under a pinned policy |
//! |---|---|---|
//! | inline `<script>` | 1000 blocks, every bundle | **runs** — pinned |
//! | `<script src=…>` | **0** | refused (and already dead in an opaque origin) |
//! | an inline event handler (`onclick=`) | **0** | would need `'unsafe-hashes'` |
//! | a `javascript:` URL | **0** | would need `'unsafe-hashes'` |
//! | a script element built from a string | 2 (`doc-converter`, `wordsmith`) | refused — **this is the `eval` amendment 1 names**, and both already refuse it in their own policy |
//! | a module loaded from the payload's own bytes (`audioWorklet.addModule` of a `blob:`) | **27** | refused without `blob:` — see [`crate::domain::apps::app_reach::ScriptSources`] |
//!
//! ⇒ **The markup half costs nothing** (rows 2–4 are zeroes), and the whole
//! cost of pinning is in the last two rows, which is the cost of R5 working.
//!
//! ⚠ **One claim this module does NOT make: that the policy is honoured.**
//! That is the probe's (`make csp-probe`, S1's `inline-script ran` arm and the
//! `inline-injected` pair). A hash the engine never checks is a policy we
//! derived against ourselves.

use sha2::{Digest as _, Sha256};

/// Every inline `<script>` body in `html`, in document order, newline-normalised
/// — the exact texts a browser hashes.
///
/// See the module doc for the five rules; this is their only implementation.
pub fn inline_script_bodies(html: &str) -> Vec<String> {
    let doc = normalize_newlines(html);
    let b = doc.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        // A comment is not markup (rule 2). An unterminated one runs to the end
        // of the document, as the tokenizer does.
        if doc[i..].starts_with("<!--") {
            match doc[i + 4..].find("-->") {
                Some(j) => i = i + 4 + j + 3,
                None => break,
            }
            continue;
        }
        match tag_name_at(&doc, i) {
            // `<style>` is raw text too, so a `<script` inside a CSS string is
            // not an element. Measured zero in the corpus; here because the
            // alternative is a scanner that is right by luck.
            Some(("style", after_name)) => {
                let (_, end) = raw_text_to(&doc, after_name, "</style");
                i = end;
            }
            Some(("script", after_name)) => {
                let Some((attrs_end, attrs)) = tag_attributes(&doc, after_name) else { break };
                let (body, end) = raw_text_to(&doc, attrs_end, "</script");
                // Rule 4: an external script has no body to hash.
                if !has_src(attrs) {
                    out.push(body.to_string());
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    out
}

/// The `script-src` source expressions for a payload — sorted and deduplicated,
/// so the policy string is a value a gate can compare.
///
/// Sorted rather than document order on purpose: two bundles differing only in
/// the order of identical blocks derive the same policy, and the string is
/// stable across a republish.
pub fn script_source_list(html: &str) -> Vec<String> {
    let mut out: Vec<String> =
        inline_script_bodies(html).iter().map(|b| csp_hash_source(b)).collect();
    out.sort();
    out.dedup();
    out
}

/// One `'sha256-<base64>'` source expression over a script body.
///
/// The digest is **not** an entity hash: it is the browser's, over the script
/// text, and `entity_hash::Hash` would wrap it in a format byte nothing here
/// wants. `base64_encode` is the crate's existing RFC 4648 encoder
/// (`content_site::embed`), reused rather than re-derived.
pub fn csp_hash_source(body: &str) -> String {
    let digest = Sha256::digest(body.as_bytes());
    format!("'sha256-{}'", crate::domain::content_site::embed::base64_encode(digest.as_slice()))
}

/// `\r\n` and lone `\r` → `\n` (rule 1). Borrows when there is nothing to do,
/// which is every bundle in the corpus — the normalisation exists for the
/// document we have not seen yet.
fn normalize_newlines(html: &str) -> std::borrow::Cow<'_, str> {
    if !html.contains('\r') {
        return std::borrow::Cow::Borrowed(html);
    }
    std::borrow::Cow::Owned(html.replace("\r\n", "\n").replace('\r', "\n"))
}

/// If a start tag for `script`/`style` opens at `at`, its name and the offset
/// just past the name. Case-insensitive, and the character after the name must
/// end it — `<scriptish>` is not `<script>`.
/// ⛔⛔ **Compared as BYTES, and that is not a style choice.** `doc[a..b]` on a
/// `&str` **panics** when either index is not a UTF-8 boundary, and `b` here is
/// a *computed* offset — `at + 1 + "script".len()` — so any `<` whose next six
/// bytes end inside a multi-byte character took the whole renderer down with
/// `byte index N is not a char boundary`. `<p>Café` is enough: `<` at 0, the
/// slice `1..7`, and `é` starts at byte 6.
///
/// Measured: **a panic on the render path, in a browser** (`B-62` increment
/// 6b's `a_release_read_app_runs_on_the_direct_arm`, whose fixture document
/// contained a `§`). The window body came up **empty** — `render_player` had
/// already cleared the container — which is `D13`'s *frozen app with no
/// sentence*, reached from an app document containing an ordinary accented
/// letter. Every other slice in this scanner indexes from an ASCII delimiter it
/// just matched; this was the one that indexed from arithmetic.
///
/// ⚠ **It is not specific to the §2 reader.** A legacy bundle takes the same
/// path (`ScriptPosture::LegacyCatalog` pins by hash too), so the corpus has
/// been one non-ASCII character away from this since the pinned policy shipped.
fn tag_name_at(doc: &str, at: usize) -> Option<(&'static str, usize)> {
    let b = doc.as_bytes();
    for name in ["script", "style"] {
        let end = at + 1 + name.len();
        if b.len() >= end && b[at + 1..end].eq_ignore_ascii_case(name.as_bytes()) {
            match doc.as_bytes().get(end) {
                None | Some(b'>') | Some(b'/') => return Some((name, end)),
                Some(c) if c.is_ascii_whitespace() => return Some((name, end)),
                _ => {}
            }
        }
    }
    None
}

/// The attribute text of a start tag whose name ends at `from`, plus the offset
/// just past its `>`. `None` if the tag is never closed.
///
/// Quote-aware, because `<script title="a>b">` is one tag and a scanner that
/// stops at the first `>` would treat the rest of the document as script body.
fn tag_attributes(doc: &str, from: usize) -> Option<(usize, &str)> {
    let b = doc.as_bytes();
    let mut i = from;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b'>' => return Some((i + 1, &doc[from..i])),
            None => {}
        }
        i += 1;
    }
    None
}

/// Raw text from `from` up to `needle` (case-insensitive), and the offset of the
/// needle — or the end of the document, which is what a browser does with an
/// unterminated raw-text element.
fn raw_text_to<'a>(doc: &'a str, from: usize, needle: &str) -> (&'a str, usize) {
    let hay = &doc[from..];
    let lower = hay.to_ascii_lowercase();
    // ⚠ Every occurrence, not the first: the tokenizer only ends the element
    // when the name is followed by a character that can end a tag name, so
    // `</scriptish>` does not close it — and a scanner that gave up on the
    // first occurrence would hash the rest of the document as one body.
    let mut at = 0usize;
    while let Some(j) = lower[at..].find(needle) {
        let j = at + j;
        if matches!(
            lower.as_bytes().get(j + needle.len()),
            None | Some(b'>') | Some(b'/') | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
                | Some(b'\x0c')
        ) {
            return (&hay[..j], from + j);
        }
        at = j + needle.len();
    }
    (hay, doc.len())
}

/// Does the attribute text carry a `src` attribute? Name-level, so
/// `data-src="x"` and a value containing `src=` are both not it.
fn has_src(attrs: &str) -> bool {
    let b = attrs.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) == Some(&b'=') {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            match b.get(i) {
                Some(&q @ (b'"' | b'\'')) => {
                    i += 1;
                    while i < b.len() && b[i] != q {
                        i += 1;
                    }
                    i += 1;
                }
                _ => {
                    while i < b.len() && !b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                }
            }
        }
        if name.eq_ignore_ascii_case("src") {
            return true;
        }
        if name.is_empty() && i == name_start {
            i += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The digest vector, computed outside this crate — `python3 -c
    /// "base64.b64encode(hashlib.sha256(b'x=1;').digest())"`, a second
    /// implementation of both primitives. If this moves, every policy this
    /// module derives stops matching in both engines at once.
    #[test]
    fn the_hash_source_is_the_browsers_spelling() {
        assert_eq!(csp_hash_source("x=1;"), "'sha256-RzC/gtEPO0pMibFM2UIEE8qSNdoNsZxwwHmx0KeQQBQ='");
        // The empty body is a real case (`<script></script>`) and hashes to the
        // sha256 of nothing, not to an error.
        assert_eq!(
            csp_hash_source(""),
            "'sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU='"
        );
    }

    /// ⛔⛔ **A multi-byte character six bytes after a `<` used to PANIC the
    /// renderer**, and the panic was on the render path: the player had already
    /// cleared the container, so the window came up empty with nothing said
    /// (`D13`). See [`tag_name_at`] for the arithmetic.
    ///
    /// Measured in a browser first (`B-62` 6b's Direct-arm e2e, whose fixture
    /// document carries a `§`); this is the same document shape natively, plus
    /// the two-byte and four-byte cases and the one that matters most — an
    /// ordinary accented word in ordinary prose.
    ///
    /// **Falsified:** restore `doc[at + 1..end]` and every assertion below
    /// panics instead of failing, which is the shape of the live defect.
    #[test]
    fn a_multibyte_character_after_a_tag_does_not_panic_the_scanner() {
        // The exact fixture document that found it, trimmed to the hazard.
        let doc = "<p>A §2.1 payload blob</p><script>x=1;</script>";
        assert_eq!(inline_script_bodies(doc), vec!["x=1;".to_string()]);

        // `<p>Café` — `<` at 0, the computed slice is 1..7, and `é` starts at
        // byte 6. An accented word in an app's own copy is all it took.
        assert_eq!(inline_script_bodies("<p>Café</p><script>y=2;</script>"), vec!["y=2;".to_string()]);

        // Two bytes, three bytes, four bytes — a boundary at every offset the
        // six-byte window can straddle.
        for filler in ["é", "§", "€", "𝄞", "🎛"] {
            for pad in ["", "a", "ab", "abc", "abcd", "abcde"] {
                let doc = format!("<b>{pad}{filler}</b><script>z=3;</script>");
                assert_eq!(
                    inline_script_bodies(&doc),
                    vec!["z=3;".to_string()],
                    "pad {pad:?} + {filler:?}"
                );
            }
        }

        // …and a multi-byte character inside the script body still hashes as
        // its own bytes, which is what the browser does.
        let with_text = "<script>t='café §';</script>";
        assert_eq!(inline_script_bodies(with_text), vec!["t='café §';".to_string()]);
        assert_eq!(script_source_list(with_text).len(), 1);
    }

    #[test]
    fn a_bodys_bytes_are_exactly_what_sits_between_the_tags() {
        let html = "<html><head><script>\nlet a = 1;\n</script></head></html>";
        assert_eq!(inline_script_bodies(html), vec!["\nlet a = 1;\n".to_string()]);
    }

    /// Rule 1. Two documents that differ only in line endings are the same
    /// document to a parser, so they must derive the same policy — otherwise a
    /// bundle authored on one platform is refused in every engine.
    #[test]
    fn crlf_normalises_before_hashing() {
        let lf = "<script>\na\nb\n</script>";
        let crlf = "<script>\r\na\r\nb\r\n</script>";
        assert_eq!(inline_script_bodies(lf), inline_script_bodies(crlf));
        assert_eq!(script_source_list(lf), script_source_list(crlf));
    }

    /// Rule 2, and the reason it is not cosmetic: without it the commented
    /// `<script>` is hashed AND the real one's end tag is consumed by the
    /// comment's, so the policy both grants bytes nobody runs and misses the
    /// script that does run.
    #[test]
    fn a_commented_out_script_is_not_a_script() {
        let html = "<!-- <script>evil()</script> --><script>good()</script>";
        assert_eq!(inline_script_bodies(html), vec!["good()".to_string()]);
    }

    /// Rule 3 — the tokenizer's rule, not ours. `entity-apps`' build refuses a
    /// body containing `</script`, so this asserts we agree with the engine
    /// about what the body would be if one ever arrived.
    #[test]
    fn a_closing_tag_inside_a_string_ends_the_element() {
        let html = r#"<script>var s = "</script>";</script>"#;
        assert_eq!(inline_script_bodies(html), vec![r#"var s = ""#.to_string()]);
    }

    /// Rule 4. An external script cannot be pinned by a hash, so it is not
    /// hashed — and a policy that hashed its (empty) body would read as
    /// covering it.
    #[test]
    fn an_external_script_is_not_hashed() {
        let html = r#"<script src="app.js"></script><script>a()</script>"#;
        assert_eq!(inline_script_bodies(html), vec!["a()".to_string()]);
        // …and `data-src` is not `src`, which a substring check gets wrong.
        let html = r#"<script data-src="x">a()</script>"#;
        assert_eq!(inline_script_bodies(html), vec!["a()".to_string()]);
        // Nor is a `src=` that is part of somebody's attribute VALUE.
        let html = r#"<script title="src=no">a()</script>"#;
        assert_eq!(inline_script_bodies(html), vec!["a()".to_string()]);
    }

    /// A `>` inside a quoted attribute value does not end the tag. Without the
    /// quote-aware scan the rest of the document becomes script body, which is
    /// one hash over the whole file and nothing that runs.
    #[test]
    fn a_quoted_attribute_may_contain_the_tag_terminator() {
        let html = r#"<script title="a>b">a()</script><p>text</p>"#;
        assert_eq!(inline_script_bodies(html), vec!["a()".to_string()]);
    }

    #[test]
    fn style_is_raw_text_so_a_script_inside_it_is_not_an_element() {
        let html = r#"<style>p::after{content:"<script>"}</style><script>a()</script>"#;
        assert_eq!(inline_script_bodies(html), vec!["a()".to_string()]);
    }

    /// `<scriptish>` is not `<script>`, in either direction.
    #[test]
    fn the_tag_name_must_end_where_the_name_ends() {
        assert!(inline_script_bodies("<scriptish>a()</scriptish>").is_empty());
        let html = "<script>a()</scriptish></script>";
        assert_eq!(inline_script_bodies(html), vec!["a()</scriptish>".to_string()]);
    }

    /// An unterminated script is script to the end of the document — the
    /// engine's behaviour, so the hash covers what the engine would run.
    #[test]
    fn an_unterminated_script_runs_to_the_end_of_the_document() {
        assert_eq!(inline_script_bodies("<script>a()"), vec!["a()".to_string()]);
    }

    /// Sorted and deduplicated: the two shipped head shapes both repeat the SDK
    /// preamble, and a policy that listed a duplicate would be longer for no
    /// grant and would differ between two encodings of the same payload.
    #[test]
    fn the_source_list_is_sorted_and_deduplicated() {
        let html = "<script>b()</script><script>a()</script><script>b()</script>";
        let list = script_source_list(html);
        assert_eq!(list.len(), 2, "the repeated block is one source: {list:?}");
        let mut sorted = list.clone();
        sorted.sort();
        assert_eq!(list, sorted);
    }

    /// ⭐⭐ **The cross-implementation census, over a BUILT corpus** — the
    /// oracle, not a vector of it.
    ///
    /// `entity-apps` hash-pins nine of its bundles in its own `<meta>` policy
    /// (`build.py`'s `lockdown()`), so every one of those documents carries the
    /// answer this module computes, written by a different implementation in a
    /// different language. Point this at a built `dist/` and it checks set
    /// equality per bundle.
    ///
    /// ```text
    /// cd <entity-apps>; git archive <sha> | tar -x -C <tmp>; (cd <tmp> && python3 build.py)
    /// make test-one T=the_extraction_rule_agrees_with_the_publishers_own_policy \
    ///      APPS_DIST=<tmp>/dist
    /// ```
    ///
    /// ⚠ **`dist/` is not in their repo and a `dist/` you did not just build is
    /// a census of your own disk** (`memory/method-how-we-measure`), which is
    /// why the path is an argument and the run prints what it found.
    /// **Measured at master `3b3b9a7f`: 52 bundles, 1000 inline blocks, 9
    /// policies carrying 225 hashes, 9/9 set-identical.**
    #[test]
    fn the_extraction_rule_agrees_with_the_publishers_own_policy_over_a_built_corpus() {
        let Ok(dir) = std::env::var("APPS_DIST") else {
            eprintln!(
                "APPS_DIST not set — skipping the corpus census (see the test's doc for the \
                 invocation; the per-shape vectors below still ran)"
            );
            return;
        };
        let mut bundles = 0usize;
        let mut blocks = 0usize;
        let mut compared = 0usize;
        let mut hashes_compared = 0usize;
        for entry in std::fs::read_dir(&dir).expect("APPS_DIST is a readable directory") {
            let path = entry.expect("a readable dir entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("html") {
                continue;
            }
            // The launcher is not a bundle.
            if path.file_name().and_then(|n| n.to_str()) == Some("index.html") {
                continue;
            }
            let html = std::fs::read_to_string(&path).expect("a readable bundle");
            bundles += 1;
            let ours = script_source_list(&html);
            blocks += inline_script_bodies(&html).len();

            // Their own policy, if this is one of the pinned bundles.
            let Some(theirs) = own_policy_hashes(&html) else { continue };
            compared += 1;
            hashes_compared += theirs.len();
            let mut ours_sorted = ours.clone();
            ours_sorted.sort();
            let mut theirs_sorted: Vec<String> = theirs.into_iter().collect();
            theirs_sorted.sort();
            theirs_sorted.dedup();
            assert_eq!(
                ours_sorted,
                theirs_sorted,
                "{}: our extraction disagrees with the publisher's own hash list. One of the \
                 two reads the document differently from the browser, and the engine will \
                 refuse whichever is wrong — silently, as a blank app.",
                path.display()
            );
        }
        eprintln!(
            "corpus census: {bundles} bundles, {blocks} inline blocks, {compared} own-policy \
             bundles, {hashes_compared} hashes compared ({dir})"
        );
        assert!(bundles > 0, "no bundles in {dir} — nothing was censused");
        assert!(
            compared > 0,
            "not one bundle in {dir} carries its own `sha256-` policy, so this census compared \
             NOTHING and would pass against any extraction rule. A census you have not \
             falsified reports what you hoped."
        );
    }

    /// The `sha256-` sources in a document's own `<meta http-equiv>` policy, if
    /// it has one. Test-only, and deliberately crude: it is reading the
    /// *publisher's* answer, not deriving ours.
    fn own_policy_hashes(html: &str) -> Option<Vec<String>> {
        let at = html.find("http-equiv=\"Content-Security-Policy\"")?;
        let rest = &html[at..];
        let content = rest.find("content=\"")? + at + "content=\"".len();
        let end = html[content..].find('"')? + content;
        let policy = &html[content..end];
        let mut out = Vec::new();
        let mut i = 0usize;
        while let Some(j) = policy[i..].find("'sha256-") {
            let start = i + j;
            let stop = policy[start + 1..].find('\'')? + start + 2;
            out.push(policy[start..stop].to_string());
            i = stop;
        }
        (!out.is_empty()).then_some(out)
    }

    /// ⭐ The shapes the cross-implementation validation covered, as vectors.
    ///
    /// The validation itself is a measurement and cannot live in a unit test —
    /// it needs the built corpus (`python3 build.py` at a named `entity-apps`
    /// commit). What it established is in the module doc: 225 hashes,
    /// set-identical to `build.py`'s own, over the nine bundles it pins. These
    /// are the per-shape cases from those documents, so a change to the rule
    /// fails here rather than waiting for the next corpus build.
    #[test]
    fn the_extraction_rule_agrees_with_the_publishers_own_lockdown() {
        // The shape `build.py` emits: `<script>\n…\n</script>`, LF either side.
        let html = "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
                    <script>\nconst A = 1;\n</script>\n\
                    <script type=\"application/json\" data-file=\"base.css\">\"p{}\"</script>\n\
                    </head><body></body></html>";
        let bodies = inline_script_bodies(html);
        assert_eq!(bodies.len(), 2, "a data block is hashed too: {bodies:?}");
        assert_eq!(bodies[0], "\nconst A = 1;\n");
        assert_eq!(bodies[1], "\"p{}\"");
        // And the policy value is the sorted set of their sources.
        let list = script_source_list(html);
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|s| s.starts_with("'sha256-") && s.ends_with('\'')));
    }
}
