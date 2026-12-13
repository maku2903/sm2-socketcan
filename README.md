# SM2 SocketCAN

A Linux USB driver written in Rust for the SM2 Pro. It exposes
standard SocketCAN interfaces to applications such as candump and SavvyCAN.

**USB ID** `20a2:0001`

The driver supports classic CAN. Use an isolated test bench.

## Install

The verified build target is openSUSE Tumbleweed x86_64, Linux 7.3.8-1-default.
Check [kernel and distribution requirements](docs/installation.md) first.
You need a Rust-enabled kernel build tree and its matching compiler.

Extract the source archive into a trusted directory. From that directory,
run as your regular user.

```bash
./install.sh --dry-run
./install.sh
```

The installer shows missing dependencies, asks before invoking the package
manager, builds a test module and requests sudo for DKMS installation.
Read the [Secure Boot instructions](docs/installation.md#secure-boot) if enabled.
Reboot with the adapter connected. To remove the driver, run
`./uninstall.sh` from the same directory and reboot.

## First connection

Find the interface whose driver is `sm2_usb`. Replace `can1` below with
its actual name. Match the bitrate to your bench. Start with passive reception.
The example uses iproute2, ethtool and can-utils.

```bash
ip -br link show type can
ethtool -i can1
sudo ip link set can1 type can bitrate 500000 listen-only on
sudo ip link set can1 up
ip -details -statistics link show can1
candump can1
```

Stop candump with Ctrl+C. To participate actively, bring the interface down,
set `listen-only off` and bring it up again. A passive receiver does not
acknowledge frames. Use another active receiver if your transmitter needs ACKs.

## Capabilities

| Feature | Scope |
| --- | --- |
| Bitrates | 125, 250, 500 and 1000 kbit/s |
| Classic CAN | 11-bit and 29-bit IDs together, data and RTR, DLC 0–8 |
| Controller modes | Normal, listen-only, one-shot or loopback, one at a time |
| Linux tools | SocketCAN sockets, ISO-TP via the Linux CAN stack, ethtool statistics |
| Additional interface | CAN2 **or** CAN3, disabled by default, experimental and untested on a physical bus |
| Limits | No CAN FD, hardware timestamps, confirmed per-frame ACK, reliable TEC/REC, bus-off reporting or automatic bus-off restart |

See [operation and troubleshooting](docs/operation.md) for mode selection,
USB recovery and test coverage. See [changes](CHANGELOG.md) and
[contributing](CONTRIBUTING.md) for development details.

## License

Project code and documentation are available under the [MIT License](LICENSE).
The kernel implementation is dual-licensed under MIT or
[GPL-2.0-only](kernel/COPYING), at your option. The module declares
`Dual MIT/GPL`. No firmware or proprietary drivers are included.
