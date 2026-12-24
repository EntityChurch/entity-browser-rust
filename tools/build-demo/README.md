# A repository B can build, end to end

`build-hello/` is a repository with one program and a build file, `.entity/build.toml`. A real
`rustc` compile with no network, in `docker.io/library/rust:1.94.1-bookworm` named by digest. It
compiles to the same bytes every time, so two builds of one version read as *one output under this
key* in the Builds window.

## Run it

1. The host's podman holds both images (nothing is pulled; `--pull=never`):
   `podman pull docker.io/library/rust:1.94.1-bookworm docker.io/library/alpine:3.22`
2. B names a runner in `~/.entity/peers/system-backend/config.toml` (the probe image; B probes it
   before admitting any build):
   `workload_runner = "docker.io/library/alpine@sha256:5291449c3df73caf6ed85e649dec1b9e818b39a5d8c871e97afc13e9cd5e8fa8"`
3. `make host-run REPOS=tools/build-demo/build-hello`. B's log says the probe passed and the
   repository was versioned and held.
4. **Repositories** → your native peer → `build-hello` → **Build**. The line under the bar names
   the run.
5. **Builds** → the run, failed ones too, with its settings; open it for the output's records.

The same from a shell: `repo build <B's peer id>/build-hello`, then `workload runs <B's peer id>`.
