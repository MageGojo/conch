// Package agent owns only the selected binary and its receipt, never service data.
package agent

import (
	"crypto/sha256"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"syscall"
)

const Version = "2.0.0"

func Main(kind string, serve func([]string) error) {
	if err := run(kind, serve); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func private(path string, dir bool) bool {
	st, err := os.Lstat(path)
	return err == nil && st.IsDir() == dir && (dir || st.Mode().IsRegular()) &&
		st.Mode().Perm()&0077 == 0 && st.Sys().(*syscall.Stat_t).Uid == uint32(os.Geteuid())
}

func digest(f *os.File) (string, error) {
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return "", err
	}
	return fmt.Sprintf("%x", h.Sum(nil)), nil
}

func deploy(exe, root, dir, receipt string) (err error) {
	if err = os.Mkdir(root, 0700); err != nil && !os.IsExist(err) {
		return err
	}
	if !private(root, true) {
		return errors.New("unsafe service directory")
	}
	// Mkdir is the no-clobber lock, including for a concurrent installer.
	if err = os.Mkdir(dir, 0700); err != nil {
		return err
	}
	stamp := filepath.Join(dir, "owner")
	defer func() {
		if err != nil {
			os.Remove(stamp)
			os.Remove(dir)
		}
	}()
	if err = os.WriteFile(stamp, []byte(receipt), 0600); err != nil {
		return err
	}
	return os.Link(exe, filepath.Join(dir, "server"))
}

func run(kind string, serve func([]string) error) error {
	syscall.Umask(0077)
	home, err := os.UserHomeDir()
	if err != nil || !filepath.IsAbs(home) {
		return errors.New("no home")
	}
	root := filepath.Join(home, ".conch-services-v2")
	dir := filepath.Join(root, kind)
	exe, err := os.Executable()
	if err != nil {
		return err
	}
	f, err := os.Open(exe)
	if err != nil {
		return err
	}
	defer f.Close()
	args := os.Args[1:]
	if len(args) == 1 && args[0] == "--version" {
		fmt.Println("conch", kind, Version)
		return nil
	}
	remove := len(args) == 2 && args[0] == "--uninstall"
	lock := syscall.LOCK_SH
	if remove && kind != "ftp" {
		lock = syscall.LOCK_EX
	}
	if err = syscall.Flock(int(f.Fd()), lock|syscall.LOCK_NB); err != nil {
		return errors.New("busy")
	}
	id, err := digest(f)
	if err != nil {
		return err
	}
	receipt := "conch:" + kind + ":" + Version + ":" + id + "\n"
	if len(args) == 2 && args[0] == "--install" {
		if args[1] != id || !private(exe, false) {
			return errors.New("binary mismatch")
		}
		if err := deploy(exe, root, dir, receipt); err != nil {
			return err
		}
		fmt.Print(receipt)
		return nil
	}
	path := filepath.Join(dir, "server")
	stamp := filepath.Join(dir, "owner")
	if !private(root, true) || !private(dir, true) || !private(path, false) || !private(stamp, false) {
		return errors.New("unmanaged service")
	}
	info, err := os.Stat(path)
	if err != nil {
		return err
	}
	source, err := f.Stat()
	if err != nil || !os.SameFile(info, source) {
		return errors.New("different executable")
	}
	saved, err := os.ReadFile(stamp)
	if err != nil || string(saved) != receipt {
		return errors.New("receipt mismatch")
	}
	if remove {
		if args[1] != id {
			return errors.New("binary changed")
		}
		if err = os.Remove(path); err != nil {
			return err
		}
		if err = os.Remove(stamp); err != nil {
			return err
		}
		// Remove empty directories only. Any other content is left in place.
		os.Remove(dir)
		os.Remove(root)
		fmt.Println("removed:" + kind)
		return nil
	}
	if len(args) == 1 && args[0] == "--check" {
		fmt.Print(receipt)
		return nil
	}
	if err := os.Chdir(home); err != nil {
		return err
	}
	return serve(args)
}
