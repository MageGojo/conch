// SSH provides authentication and the stream. No sshd subsystem registration.
package main

import (
	"errors"
	"io"
	"os"

	"conch.local/server/internal/agent"
	"github.com/pkg/sftp"
)

type stdio struct {
	io.Reader
	io.Writer
}

func (stdio) Close() error { return nil }

func main() {
	agent.Main("sftp", func(args []string) error {
		if len(args) != 0 {
			return errors.New("expected SSH stdio")
		}
		s, err := sftp.NewServer(stdio{os.Stdin, os.Stdout})
		if err != nil {
			return err
		}
		defer s.Close()
		if err = s.Serve(); errors.Is(err, io.EOF) {
			return nil
		}
		return err
	})
}
