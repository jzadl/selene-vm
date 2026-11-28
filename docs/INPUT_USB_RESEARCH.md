# Selene Input & USB Research (Step 6)

## DTB Findings (`reports/s-dtb.dts`)
- **Keypad**: `/kp@10010000` (MediaTek keypad controller `mediatek,kp` at `0x10010000`).
- **Touch**: `/touch` (`compatible = "mediatek,touch"`) and `/xiaomi_touch` (`compatible = "xiaomi-touch"`).
- **USB Gadget**: `usb0@11200000` (`compatible = "mediatek,mt6768-usb20"`, reg `0x11200000` size `0x10000`, PHY `0x11cc0000` size `0x10000`) — MediaTek MUSB2.0 OTG controller (not `mtu3`).

## Host/Platform Notes
- **Linux**: USB/IP (`usbip` + `vhci_hcd` kernel module) can attach virtual USB gadget devices; QEMU `usb-redir` or `virtio-net` / `user` net + ADB TCP forwarding (`host 5555 -> guest 5555`) works on both Linux and macOS.
- **macOS**: `vhci_hcd` is Linux-only; macOS uses QEMU `user` networking + ADB TCP port forwarding (`127.0.0.1:5555`) and QEMU keyboard/pointer events.
