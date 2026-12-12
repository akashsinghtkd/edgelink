# EdgeLink — Microsoft Store listing

Copy these into Partner Center (Store listings → English).

## Product name
EdgeLink

## Short description (Store "Short description", ≤ 1000 chars, shown at the top)
Use one mouse and keyboard across your Mac and Windows PC. Move the pointer off the edge of one screen and keep working on the other, copy on one and paste on the other, and send files between them — all encrypted, over your own network.

## Description
EdgeLink turns your Mac and your Windows PC into one desk.

Move your pointer off the edge of your Mac's screen and it carries on onto your PC, at the right height, with your Mac's keyboard and trackpad. Or switch it round and use your PC's mouse and keyboard on your Mac. Shortcuts feel native both ways: ⌘C on the Mac is Ctrl+C on the PC.

• Seamless edge crossing — arrange your screens like in Display settings, and the pointer crosses exactly where they touch.
• Shared clipboard — copy text or an image on one computer, paste it on the other. Passwords from password managers are never shared.
• Send files and folders — drop them on the EdgeLink window and they arrive in Downloads on the other computer.
• Either computer in charge — use the Mac's keyboard on the PC, or the PC's mouse and keyboard on the Mac.
• Encrypted end to end — every movement, key, copy and file is encrypted (X25519 + ChaCha20-Poly1305). A computer only connects after you approve it and the codes match.
• Reconnects by itself — restart either computer and they pick up where they left off.
• No account, no cloud, no tracking — everything stays on your own network.

EdgeLink for Windows works together with the free EdgeLink app for macOS, available at https://akashsinghtkd.github.io/edgelink/

## What's new in this version
Send files and folders between your Mac and PC. Use your PC's mouse and keyboard to control your Mac.

## Product features (one per line, up to 20)
Share one mouse and keyboard between a Mac and a Windows PC
Pointer crosses where your screens touch
Shared clipboard for text and images
Send files and folders in either direction
Use the PC's mouse and keyboard on the Mac
Mac shortcuts work on Windows (⌘ becomes Ctrl)
End-to-end encrypted, approved with a six-digit code
Works over your home Wi‑Fi or network, no internet needed
Starts with Windows and reconnects automatically

## Search terms (up to 7)
mouse sharing
keyboard sharing
Mac and PC
KVM
share clipboard
file transfer
multiple computers

## Category
Productivity (subcategory: none) — or Utilities & tools

## Privacy policy URL
https://akashsinghtkd.github.io/edgelink/privacy.html

## Website
https://akashsinghtkd.github.io/edgelink/

## Support contact
https://github.com/akashsinghtkd/edgelink/issues

## Copyright
© 2026 EdgeLink

## System requirements (notes)
Needs the EdgeLink app on a Mac (macOS 12 or later) on the same network.

---

## Submission options → Restricted capability justification (runFullTrust)

EdgeLink is a desktop app that shares one mouse and keyboard between this PC and a Mac on the same local network (a software KVM, like Synergy or Microsoft's Mouse without Borders). It needs full trust because:

1. It places the pointer and types keys on this PC when the user controls it from their Mac (SendInput).
2. When the user turns on "Use this PC's mouse and keyboard", it watches the mouse and keyboard with low‑level hooks so the pointer can move onto the Mac when it reaches the screen edge the user arranged. Input is only forwarded while the pointer is on the Mac, only to a computer the user approved with a matching six‑digit code, and it is encrypted end to end. Nothing is recorded or stored.
3. It reads and writes the clipboard (shared clipboard, which the user can switch off) and listens on the local network (TCP 47801, UDP 47800) for the user's own Mac.

No data is sent to any server. Privacy policy: https://akashsinghtkd.github.io/edgelink/privacy.html

## Notes for certification (testers)
To test, install EdgeLink on a Mac from https://akashsinghtkd.github.io/edgelink/ and on this PC, on the same network. On the Mac click "+ Add device", choose this PC, and approve the matching code on the PC. Without a Mac, the app opens, shows "Ready to pair", and runs in the system tray.
