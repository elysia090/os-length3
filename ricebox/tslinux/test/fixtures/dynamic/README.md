# Ordinary dynamic ELF fixture

An AMD64 C PIE with a separately linked library. The program needs the
library's constructor and calls a library function, then prints
`dynamic-pie:42` and a newline. It uses an ordinary interpreter path and a
standard `$ORIGIN` runpath, with no library or interpreter override.

[Granted libraries](../../GRANTED-LIBRARIES.md) runs it with musl and with
Debian's glibc. [stage-musl.sh](stage-musl.sh) makes the musl root from the
pinned release. [stage.sh](stage.sh) makes the glibc one:

```sh
sh ricebox/tslinux/test/fixtures/dynamic/stage.sh LIBC6_DEB NEW_ROOT
```

Supply the exact `libc6_2.41-12+deb13u5_amd64.deb` from the Debian trixie
signed Packages index. The hash in [libc6.sha256](libc6.sha256) is the
release-index pin, not merely a checksum from the unpacked tree. Staging is
offline: it verifies the archive and package identity before extracting
payloads, and installs nothing. The only build input beyond that archive is
an AMD64 C toolchain (`SODS_FIXTURE_CC` selects it). The package supplies the
matching interpreter and libc together.
