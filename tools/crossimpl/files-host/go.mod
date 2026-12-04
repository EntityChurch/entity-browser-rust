// The FILES cross-host oracle's host half (`make crossimpl-files`). It lives in
// THIS repo and consumes entity-workbench-go read-only through `go.work` — no
// file in their tree is written, staged or built into it. Same boundary as
// `tools/crossimpl/gpin4`.
module entity-browser-rust/tools/crossimpl/files-host

go 1.25.0
