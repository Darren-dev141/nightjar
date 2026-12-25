# ps5-std-rt (vendored)

Source: <https://github.com/neokuze/ps5-rust>, `crates/ps5-std-rt`, at commit
`19a6ac08d22ca997f8938ab592dbe74751aa7e45`. Copied in unmodified so the fork builds
without an external git dependency; `COPYING` is that repo's GPL-3.0 license text.

License: GPL-3.0-or-later (its own license; Nightjar's own code stays GPL-3.0-only).

The upstream `crates/ps5-std-rt/README` sections live in ps5-rust's README; the short
version: it makes Rust's FreeBSD `std` link and run as a PS5 payload, bridging the
FreeBSD 11 kernel's gaps (getrandom, stat/dirent/kevent layouts, accept4,
fcntl(F_DUPFD_CLOEXEC), error-checking syscall stubs, rest-mode-safe blocking recv).
