# Release follow-up

## Before the first real upgrade

- Close old clients. Keep a private offline backup. Read [access and migration](SECURITY_SCOPE.md); inspect the old connection list before the first mutation. Do not delete the OS credential store.
- Test first-run keychain prompts in each signed application. The automated suite uses an isolated store and does not inspect real user credentials.
- For remote office use a known client public key, a specific LAN or VPN interface and a normal local account. Compare the displayed host fingerprint on first connect. Leave the feature stopped when not needed.

## Environment-dependent verification

- Windows and Linux runners: compile and run the native desktop, check OS vault integration and actual OpenSSH installation paths. Use the CI dependency-advisory job as a separate gate.
- Physical devices: test suspended sessions, USB disconnect, Wi-Fi roaming and ADB permission changes on disposable targets. No automatic writes on reconnect.
- Check application signing, notarization and packaging independently from source verification. Do not publish builds automatically.
