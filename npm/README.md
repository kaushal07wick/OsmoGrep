# OsmoGrep

A terminal coding agent for building features, understanding code, and fixing bugs.

```sh
npm install -g osmogrep
# or
pnpm add -g osmogrep

osmogrep
```

To install and start in one project, run `npx addfmb osmogrep`. It adds OsmoGrep as a development dependency. For a temporary session, run `pnpm dlx osmogrep`. GitHub releases include a launcher tarball named `osmogrep-npm.tgz`.

Requires Node.js 22.19+. This small package downloads the matching, checksummed
Rust executable on its first launch and reuses it afterward. It does not depend
on install scripts, so pnpm's blocked lifecycle scripts do not prevent setup.
Supported releases: macOS Apple silicon, Linux x64 with glibc, Windows x64.
On macOS and Linux, the launcher replaces itself with the Rust executable;
no npm launcher process stays resident. Windows retains its signal-forwarding
launcher. In supported terminals such as Ghostty and Kitty, Rust draws the
startup screen and handles ordinary draft editing. Chat, settings and other
advanced views still use Node.js.
macOS and iPhone companions are optional downloads inside Settings → Workspace;
they are not included in the npm package or the Rust executable.

[Documentation](https://github.com/kaushal07wick/OsmoGrep#readme) · [Issues](https://github.com/kaushal07wick/OsmoGrep/issues)
