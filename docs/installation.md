# Installation and compatibility

## Check your kernel

Run `./install.sh --dry-run` for a read-only diagnosis and package plan.
A nonzero result means the kernel or compiler check failed. The package plan
is a starting point. Package availability depends on your configured repositories.

| Distribution | Installer | Evidence for x86_64 |
| --- | --- | --- |
| openSUSE Tumbleweed | zypper | 7.3.8-1-default, rustc 1.100.1, DKMS 3.4.5. Module build, signing and load tested |
| Arch Linux | pacman | 7.3.8-arch1-1 headers include Rust metadata. Build and load unverified |
| Fedora | dnf | 7.2.11-300.fc45 kernel-devel includes Rust metadata. Build and load unverified |
| Ubuntu | apt-get | 7.0.0-48 and 7.3.0-15 generic headers link to separate linux-lib-rust packages. Build and load unverified. 6.8.0-155 uses an older compiler |
| Linux Mint | apt-get | Package plan tested with a simulated Ubuntu kernel name only |
| Debian | apt-get | 6.12.117+deb13-amd64 lacks CONFIG_RUST. The inspected 7.3.8+deb14-amd64 headers lack libkernel.rmeta |

Check the build directory at `/lib/modules/$(uname -r)/build`. It must contain
a configured kernel with USB, CAN, CAN_DEV, CAN_RAW and RUST, generated
bindings and `rust/libkernel.rmeta`. The compiler version string must match
CONFIG_RUSTC_VERSION_TEXT. The build looks for system rustc and versioned
installations. Rust 1.87 is a language and library minimum. Kernel APIs may
require a newer toolchain. A distribution name or version alone cannot
establish compatibility.

Build dependencies include Bash, GNU make, GCC, binutils, libclang, kmod,
OpenSSL and DKMS with signing support. If system bindgen is unavailable,
Cargo downloads and builds bindgen-cli 0.73.2 under target/tools. DKMS keeps
a copy for future builds. Review the sources and use a private, trusted
directory. Install mokutil for Secure Boot checks.

## Installation options

- `./install.sh --check` tests DKMS compilation, temporary signing, kernel
  version and USB alias resolution without sudo or system installation.
  Cargo may need network access for bindgen. No adapter is needed.
- `./install.sh` runs the check and installs sm2-socketcan/0.1.0 for the
  running kernel. The module is named sm2_usb. DKMS autoinstall is enabled.
  Verify `dkms status` after kernel or compiler updates before booting a new kernel.
- `./install.sh --name` also installs a systemd link rule for can-sm2.
  Use only with a single adapter and a single port on initial installation.
  Multiple ports compete for the same name.
- `./install.sh --migrate` replaces managed development registrations
  sm2_usb/0.1.0 and sm2_usb/0.2.0 for a single kernel. Check `dkms status`
  first. The new build completes before removal. The installer retains old
  source directories and attempts to restore registrations on failure.
  Resolve custom names and multi-kernel installations manually.
- `./uninstall.sh` removes this managed DKMS version across kernels and
  its unchanged link rule. It leaves dependencies, legacy sources and
  signing keys intact. It does not restore an older version.

Installation and removal leave any loaded module running until reboot.
The USB alias selects the driver automatically on connection. Configure the
bitrate and bring the new interface up after each connection.

## Secure Boot

Check `mokutil --sb-state` and `modinfo -F signer sm2_usb`. The test key
is disposable. System DKMS uses its own signing configuration. A signature
alone gives no guarantee that the running kernel trusts it.

If Secure Boot is enabled, installation rejects an unsigned module. For a
recognized certificate serial, the installer displays the SHA-256 fingerprint
and checks enrollment with mokutil. Verify the certificate against your
system DKMS configuration before accepting it. Enrolling a key extends trust
to other modules signed with that key. The installer never enrolls keys or
changes firmware settings. If appropriate, run the printed import command
yourself and approve enrollment in the boot manager on reboot. For a custom
key path or unknown boot state, check with your system administrator.
Enforced Secure Boot has not been tested end to end.
