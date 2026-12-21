// Passive FTP for the private SSH tunnel, never a public FTP daemon.
package main

import (
	"bufio"
	"conch.local/server/internal/agent"
	"crypto/subtle"
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"path"
	"strings"
	"syscall"
	"time"
)

func main() { agent.Main("ftp", serve) }

func serve(args []string) error {
	if len(args) != 0 || os.Geteuid() == 0 {
		return errors.New("use a non-root SSH account")
	}
	const share = "Conch-FTP"
	if err := os.Mkdir(share, 0700); err != nil && !os.IsExist(err) {
		return err
	}
	st, err := os.Lstat(share)
	if err != nil || !st.IsDir() || st.Mode().Perm()&0077 != 0 || st.Sys().(*syscall.Stat_t).Uid != uint32(os.Geteuid()) {
		return errors.New("expected a private Conch-FTP directory")
	}
	root, err := os.OpenRoot(share)
	if err != nil {
		return err
	}
	defer root.Close()
	input := bufio.NewReaderSize(os.Stdin, 256)
	secret, err := input.ReadSlice('\n')
	if err != nil || len(secret) < 13 || len(secret) > 129 {
		return errors.New("invalid password")
	}
	pass := string(secret[:len(secret)-1])
	clear(secret)
	ln, err := net.Listen("tcp4", "127.0.0.1:2121")
	if err != nil {
		return err
	}
	defer ln.Close()
	// Both SSH EOF and removal by another client terminate this session.
	const bin = ".conch-services-v2/ftp/server"
	original, err := os.Stat(bin)
	if err != nil {
		return err
	}
	go func() { input.ReadByte(); ln.Close() }()
	go func() {
		for range time.Tick(200 * time.Millisecond) {
			current, err := os.Stat(bin)
			if err != nil || !os.SameFile(original, current) {
				fmt.Println("CONCH_FTP_V2_REMOVED")
				ln.Close()
				return
			}
		}
	}()
	fmt.Println("CONCH_FTP_V2_READY")
	slots := make(chan struct{}, 12)
	for {
		socket, err := ln.Accept()
		if errors.Is(err, net.ErrClosed) {
			return nil
		}
		if err != nil {
			return err
		}
		select {
		case slots <- struct{}{}:
			go func() { defer func() { <-slots }(); client(socket, root, pass) }()
		default:
			socket.Close()
		}
	}
}

func relative(cwd, arg string) string {
	if path.IsAbs(arg) {
		cwd = "/"
	}
	return strings.TrimPrefix(path.Join(cwd, arg), "/")
}

func client(c net.Conn, fs *os.Root, pass string) {
	defer c.Close()
	var passive *net.TCPListener
	closeData := func() {
		if passive != nil {
			passive.Close()
			passive = nil
		}
	}
	defer closeData()
	reply := func(s string) { fmt.Fprint(c, s+"\r\n") }
	reply("220 Conch FTP v2")
	scanner := bufio.NewScanner(c)
	scanner.Buffer(make([]byte, 4096), 4096)
	var nameOK, auth bool
	var rename string
	var attempts int
	cwd := "/"
	for {
		c.SetDeadline(time.Now().Add(5 * time.Minute))
		if !scanner.Scan() {
			return
		}
		cmd, arg, _ := strings.Cut(scanner.Text(), " ")
		cmd = strings.ToUpper(cmd)
		if strings.ContainsAny(arg, "\x00\r\n") {
			return
		}
		switch cmd {
		case "USER":
			auth = false
			nameOK = arg == "conch"
			rename = ""
			closeData()
			reply("331 Password required")
			continue
		case "PASS":
			auth = nameOK && subtle.ConstantTimeCompare([]byte(pass), []byte(arg)) == 1
			if auth {
				reply("230 Logged in")
			} else {
				attempts++
				time.Sleep(300 * time.Millisecond)
				reply("530 Authentication failed")
				if attempts >= 3 {
					return
				}
			}
			continue
		case "QUIT":
			reply("221 Bye")
			return
		case "FEAT":
			reply("211-Features\r\n EPSV\r\n UTF8\r\n SIZE\r\n MDTM\r\n MLST type*;size*;modify*;\r\n211 End")
			continue
		case "NOOP", "OPTS":
			reply("200 OK")
			continue
		case "SYST":
			reply("215 UNIX Type: L8")
			continue
		}
		if !auth {
			reply("530 Log in first")
			continue
		}
		if cmd == "CDUP" {
			cmd = "CWD"
			arg = ".."
		}
		p := relative(cwd, arg)
		if p == "" {
			p = "."
		}
		fail := func() { reply("550 File unavailable") }
		switch cmd {
		case "TYPE":
			reply("200 Binary transfers")
		case "PWD", "XPWD":
			reply("257 \"" + strings.ReplaceAll(cwd, "\"", "\"\"") + "\"")
		case "CWD":
			st, err := fs.Stat(p)
			if err != nil || !st.IsDir() {
				fail()
				continue
			}
			cwd = path.Clean("/" + p)
			reply("250 Changed directory")
		case "SIZE", "MDTM":
			st, err := fs.Stat(p)
			if err != nil || !st.Mode().IsRegular() {
				fail()
				continue
			}
			if cmd == "SIZE" {
				reply(fmt.Sprintf("213 %d", st.Size()))
			} else {
				reply("213 " + st.ModTime().UTC().Format("20060102150405"))
			}
		case "MKD":
			if fs.Mkdir(p, 0700) != nil {
				fail()
			} else {
				reply("257 Created")
			}
		case "RMD", "DELE":
			st, err := fs.Lstat(p)
			if p == "." || err != nil || (cmd == "RMD") != st.IsDir() || fs.Remove(p) != nil {
				fail()
			} else {
				reply("250 Removed")
			}
		case "RNFR":
			rename = ""
			if _, err := fs.Lstat(p); err != nil || p == "." {
				fail()
			} else {
				rename = p
				reply("350 Send RNTO")
			}
		case "RNTO":
			if rename == "" || fs.Rename(rename, p) != nil {
				fail()
			} else {
				reply("250 Renamed")
			}
			rename = ""
		case "PASV", "EPSV":
			closeData()
			for port := 2122; port <= 2125; port++ {
				listener, err := net.ListenTCP("tcp4", &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1), Port: port})
				if err != nil {
					continue
				}
				passive = listener
				if cmd == "PASV" {
					reply(fmt.Sprintf("227 Entering Passive Mode (127,0,0,1,%d,%d)", port/256, port%256))
				} else {
					reply(fmt.Sprintf("229 Entering Extended Passive Mode (|||%d|)", port))
				}
				break
			}
			if passive == nil {
				reply("425 No free passive port")
			}
		case "RETR", "STOR", "LIST", "MLSD", "NLST":
			if passive == nil {
				reply("425 Use PASV or EPSV")
				continue
			}
			passive.SetDeadline(time.Now().Add(15 * time.Second))
			reply("150 Opening data connection")
			data, err := passive.AcceptTCP()
			closeData()
			if err != nil {
				reply("425 Data channel unavailable")
				continue
			}
			data.SetDeadline(time.Now().Add(30 * time.Minute))
			err = transfer(data, fs, cmd, p)
			data.Close()
			if err != nil {
				reply("426 Transfer failed")
			} else {
				reply("226 Transfer complete")
			}
		default:
			reply("502 Unsupported command")
		}
	}
}

func transfer(out io.ReadWriter, fs *os.Root, cmd, p string) error {
	if cmd == "STOR" {
		f, err := fs.OpenFile(p, os.O_CREATE|os.O_TRUNC|os.O_WRONLY, 0600)
		if err != nil {
			return err
		}
		_, err = io.Copy(f, out)
		return errors.Join(err, f.Close())
	}
	f, err := fs.Open(p)
	if err != nil {
		return err
	}
	defer f.Close()
	if cmd == "RETR" {
		_, err = io.Copy(out, f)
		return err
	}
	for {
		entries, err := f.Readdir(128)
		for _, entry := range entries {
			name := entry.Name()
			if strings.ContainsAny(name, "\r\n") || !(entry.Mode().IsRegular() || entry.IsDir()) {
				continue
			}
			var line string
			switch cmd {
			case "NLST":
				line = name
			case "MLSD":
				kind := "file"
				if entry.IsDir() {
					kind = "dir"
				}
				line = fmt.Sprintf("type=%s;size=%d;modify=%s; %s", kind, entry.Size(), entry.ModTime().UTC().Format("20060102150405"), name)
			default:
				line = fmt.Sprintf("%s 1 conch conch %d %s %s", entry.Mode(), entry.Size(), entry.ModTime().UTC().Format("Jan _2 15:04"), name)
			}
			if _, e := io.WriteString(out, line+"\r\n"); e != nil {
				return e
			}
		}
		if errors.Is(err, io.EOF) {
			return nil
		}
		if err != nil {
			return err
		}
	}
}
