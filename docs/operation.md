# Operation and troubleshooting

## Modes and channels

Use `ip link set can1 down` with administrator rights before changing
settings. Select one controller mode at a time. For example, on an isolated
bench after passive reception, use the actual interface name in place of can1.

```bash
sudo ip link set can1 down
sudo ip link set can1 type can bitrate 500000 listen-only off loopback on
sudo ip link set can1 up
ip -details link show can1
```

Set `loopback off` while down to return to normal mode, or select
`one-shot on` to disable controller retransmission. Local socket echo is
independent of controller loopback.

CAN1 is always enabled. For an optional second port, disconnect all SM2
adapters and close their sockets first. This change affects every SM2 on the
host. Use the default interface naming scheme.

```bash
sudo modprobe -r sm2_usb
sudo modprobe sm2_usb experimental_can=2
```

Reconnect and check `ip -br link show type can`. Value 3 selects CAN3 instead.
Both routes share one controller. Value 0 restores the default on reload.
**CAN2 and CAN3 are experimental and untested on a physical bus.** Internal
loopback verifies USB routing only. Do not infer wiring from interface numbers.

## Diagnostics

```bash
dkms status
modinfo sm2_usb
ip -details -statistics link show can1
ethtool -i can1
ethtool -S can1
```

- **Build fails with E0514** — compare the exact system compiler with
  CONFIG_RUSTC_VERSION_TEXT. Kernel updates may require matching tools.
- **No interface** — check USB ID 20a2:0001, the running kernel, module
  signing and kernel logs. Close other programs claiming the USB interface.
- **Port fails to open** — the driver checks firmware compatibility when
  opening the port. Check the kernel log for errors. Matching the USB ID
  alone does not guarantee compatibility.
- **No traffic** — check bus power, bitrate, termination and an active peer.
  Inspect tx_timeouts, usb_poll_failures, usb_resyncs and usb_resumes.
- **USB interruption** — close and reopen all ports on that adapter if
  recovery fails. After unplugging, discover the new name and reconfigure
  the port. Reopen application sockets. Frames may be lost. Avoid automatically
  replaying operations whose outcome is unknown.

The isolated TX timeout tracks one pending write. It defaults to 10 ms of
receive silence with a one-second overall limit. Module parameter
`single_tx_ms` accepts 10, 20 or 1000. A timeout reports a host observation.
Successful submission does not prove a bus ACK. ERROR-ACTIVE on open is
an initial software state. Applications requiring controller error counters
or precise bus-off reporting should use a different interface.

## Test coverage

Development tests with a DSD TECH peer covered CAN1
at the four advertised rates. At 500 kbit/s they included mixed IDs, 36,000
variable-DLC frames at full offered load, recovery after overload, 24 ISO-TP
transfers up to 4095 bytes and 60,000 frames per direction over one minute.
SavvyCAN reception was checked separately. These measurements predate
release packaging. They are not throughput guarantees.

The release packaging was tested with isolated DKMS builds and an offline
openSUSE virtual machine. Physical secondary buses, host suspend, enforced
Secure Boot and an eight-hour endurance run remain unverified.
