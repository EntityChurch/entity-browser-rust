// files-host — an `entity-workbench-go` peer that holds two FILES folders, grants
// ONE of them to a named reader, and listens. The host half of
// `make crossimpl-files` (`A-23b-3`, FILES Amendment 5's `FILES-READ-THROUGH-THE-FOLDER`).
//
// ## It CONSUMES their peer. It does not reimplement one.
//
// Every call below is an exported function of their tree, the same ones their
// own `cmd_folder_follow_test.go` seeds a followed folder with:
//
//	shellboot.Bootstrap + BringUpListener — the substrate entity-shell boots on
//	workbench.CreateFilesFolder / WriteFilesFile — the folder and its files
//	workbench.SaveAccessPolicy(FolderFollowerGrants) — the share, A5-1's grant
//
// Their CLI has no verb that grants a FILES folder to another peer (`share
// <root>` is the LOCAL-FILES mount share), so this is the smallest program that
// drives their host the way their own tests do. **No `-open-access`**: the grant
// is the thing measured, and a wildcard would pass every road.
//
// ## The exchange, through one directory (`-state`)
//
//  1. waits for `reader.pid` — the grant names the reader, so it must exist first;
//  2. seeds, grants, and writes `host.env` (KEY=value, one per line);
//  3. serves until `done` appears or `-timeout` passes, then exits by itself,
//     so the rig never has to signal a process.
package main

import (
	"context"
	"encoding/hex"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"entity-workbench-go/shellboot"
	"entity-workbench-go/workbench"
	"entity-workbench-go/workbench/filesplane"
)

func main() {
	listen := flag.String("listen", "ws://0.0.0.0:9321/ws", "the ws listener the reader dials")
	state := flag.String("state", "", "the directory shared with the reader")
	timeout := flag.Duration("timeout", 5*time.Minute, "exit after this long even if `done` never appears")
	falsify := flag.Bool("falsify", false, "grant BOTH folders: the reader's negative roads must then go red")
	flag.Parse()
	if *state == "" {
		fail("-state is required")
	}
	if err := run(*listen, *state, *timeout, *falsify); err != nil {
		fail(err.Error())
	}
}

func run(listen, state string, timeout time.Duration, falsify bool) error {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()

	cfg := shellboot.Config{StorageKind: "memory", ListenAddr: listen}
	peer, _, err := shellboot.Bootstrap(ctx, cfg)
	if err != nil {
		return fmt.Errorf("bootstrap: %w", err)
	}
	defer peer.Close()
	li, err := shellboot.BringUpListener(ctx, peer, cfg)
	if err != nil {
		return fmt.Errorf("listen: %w", err)
	}
	if li != nil {
		say("files-host: " + li.Summary())
	}

	reader, err := waitFor(ctx, filepath.Join(state, "reader.pid"))
	if err != nil {
		return fmt.Errorf("no reader.pid: %w", err)
	}
	say("files-host: reader " + reader)

	shared, err := workbench.CreateFilesFolder(peer.Store(), "Shared")
	if err != nil {
		return fmt.Errorf("shared folder: %w", err)
	}
	private, err := workbench.CreateFilesFolder(peer.Store(), "Private")
	if err != nil {
		return fmt.Errorf("private folder: %w", err)
	}
	notes, err := workbench.WriteFilesFile(peer, shared.ID, "notes.md", []byte("the notes"), workbench.FilesFileWriteOptions{})
	if err != nil {
		return fmt.Errorf("notes.md: %w", err)
	}
	secret, err := workbench.WriteFilesFile(peer, private.ID, "secret.txt", []byte("ssh"), workbench.FilesFileWriteOptions{})
	if err != nil {
		return fmt.Errorf("secret.txt: %w", err)
	}
	granted := []string{shared.ID}
	if falsify {
		granted = append(granted, private.ID)
		say("files-host: ⚠ -falsify: granting the PRIVATE folder too")
	}
	if err := workbench.SaveAccessPolicy(peer.Store(), reader,
		workbench.FolderFollowerGrants(peer.PeerID(), granted),
		"crossimpl-files: the reader may read Shared, and nothing else"); err != nil {
		return fmt.Errorf("grant: %w", err)
	}

	env := []string{
		"GO_PID=" + peer.PeerID(),
		"SHARED_ID=" + shared.ID,
		"PRIVATE_ID=" + private.ID,
		"NOTES_REL=" + notes.Rel,
		"NOTES_HASH=" + hex.EncodeToString(notes.Content.Bytes()),
		"SECRET_REL=" + secret.Rel,
		"SECRET_HASH=" + hex.EncodeToString(secret.Content.Bytes()),
		"SHARED_NS=" + filesplane.ContentNamespace(shared.ID),
		"PRIVATE_NS=" + filesplane.ContentNamespace(private.ID),
	}
	tmp := filepath.Join(state, "host.env.tmp")
	if err := os.WriteFile(tmp, []byte(strings.Join(env, "\n")+"\n"), 0o644); err != nil {
		return err
	}
	if err := os.Rename(tmp, filepath.Join(state, "host.env")); err != nil {
		return err
	}
	say("files-host: seeded and granted; serving until `done`")

	if _, err := waitFor(ctx, filepath.Join(state, "done")); err != nil {
		say("files-host: no `done` before the timeout; exiting")
	}
	return nil
}

// waitFor polls for a file and returns its trimmed contents.
func waitFor(ctx context.Context, path string) (string, error) {
	for {
		if b, err := os.ReadFile(path); err == nil {
			return strings.TrimSpace(string(b)), nil
		}
		select {
		case <-ctx.Done():
			return "", ctx.Err()
		case <-time.After(200 * time.Millisecond):
		}
	}
}

func say(s string) { fmt.Fprintln(os.Stderr, s) }

func fail(s string) {
	fmt.Fprintln(os.Stderr, "files-host: "+s)
	os.Exit(1)
}
