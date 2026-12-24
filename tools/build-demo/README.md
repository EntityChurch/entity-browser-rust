# A repository B can build, end to end

`build-hello/` is a repository with one program and a build file, `.entity/build.toml`. A real
`rustc` compile with no network, in `docker.io/library/rust:1.94.1-bookworm` named by digest. It
compiles to the same bytes every time, so two builds of one version read as *one output under this
key* in the Builds window.

## Run it

1. `make host-run REPOS=tools/build-demo/build-hello`. B's log says the repository was versioned and
   held. Nothing to configure: B serves builds on the host's rootless podman (`B-406`).
2. **Repositories** → your native peer → `build-hello` → **Build**. The first build pulls the rust
   image by its digest (the build file's `[image]`), runs the runner's no-op on it, then the step.
   The line under the bar names the run.
3. **Builds** → the run, failed ones too, with its settings; open it for the output's records.

The same from a shell: `repo build <B's peer id>/build-hello`, then `workload runs <B's peer id>`.
