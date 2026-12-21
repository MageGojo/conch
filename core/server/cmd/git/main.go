// Git smart transport over SSH stdio. No remote git binary or daemon.
package main

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"github.com/go-git/go-git/v5/plumbing/protocol/packp"
	"github.com/go-git/go-git/v5/plumbing/transport/server"
	"io"
	"os"
	"path/filepath"
	"strings"
	"syscall"

	"conch.local/server/internal/agent"
	git "github.com/go-git/go-git/v5"
	"github.com/go-git/go-git/v5/plumbing"
	"github.com/go-git/go-git/v5/plumbing/transport"
	"github.com/go-git/go-git/v5/plumbing/transport/file"
)

func main() { agent.Main("git", serve) }
func serve(args []string) error {
	if len(args) != 2 {
		return errors.New("expected operation and repository")
	}
	op, name := args[0], args[1]
	if name == "" || strings.HasPrefix(name, "-") || strings.ContainsAny(name, ":\\\r\n\x00") || filepath.Clean(name) != name || strings.Contains(name, "..") {
		return errors.New("invalid path")
	}
	if op == "init" {
		if name != filepath.Base(name) || strings.HasPrefix(name, ".") || !strings.HasSuffix(name, ".git") {
			return errors.New("expected name.git")
		}
		if err := os.Mkdir(name, 0700); err != nil {
			return err
		}
		_, err := git.PlainInitWithOptions(name, &git.PlainInitOptions{Bare: true, InitOptions: git.InitOptions{DefaultBranch: plumbing.NewBranchReferenceName("main")}})
		return err
	}
	path, err := filepath.Abs(name)
	if err != nil {
		return err
	}
	info, err := os.Lstat(path)
	if os.IsNotExist(err) && op == "status" {
		fmt.Println("missing")
		return nil
	}
	if err != nil || !info.IsDir() {
		return errors.New("not a repository directory")
	}
	r, err := git.PlainOpen(path)
	if err != nil {
		return err
	}
	if op == "status" {
		fmt.Println("ready")
		return nil
	}
	switch op {
	case "upload-pack":
		ep, err := transport.NewEndpoint(path)
		if err != nil {
			return err
		}
		session, err := server.DefaultServer.NewUploadPackSession(ep, nil)
		if err != nil {
			return err
		}
		defer session.Close()
		ctx := context.Background()
		refs, err := session.AdvertisedReferencesContext(ctx)
		if err != nil {
			return err
		}
		if err := refs.Encode(os.Stdout); err != nil {
			return err
		}
		// git ls-remote ends after the advertisement with a flush, not a want.
		reader := bufio.NewReader(os.Stdin)
		header, err := reader.Peek(4)
		if (len(header) == 0 && errors.Is(err, io.EOF)) || string(header) == "0000" {
			return nil
		}
		if err != nil {
			return err
		}
		req := packp.NewUploadPackRequest()
		if err = req.Decode(reader); err != nil {
			return err
		}
		resp, err := session.UploadPack(ctx, req)
		if err != nil {
			return err
		}
		return resp.Encode(os.Stdout)
	case "receive-pack":
		cfg, err := r.Config()
		if err != nil || !cfg.Core.IsBare {
			return errors.New("push requires a bare repository")
		}
		dir, err := os.Open(path)
		if err != nil {
			return err
		}
		defer dir.Close()
		if err = syscall.Flock(int(dir.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); err != nil {
			return errors.New("concurrent push")
		}
		return file.ServeReceivePack(path)
	default:
		return errors.New("unknown Git operation")
	}
}
