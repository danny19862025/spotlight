# Spotlight for Windows — download

**[Spotlight-0.4.0-windows-x64.zip](Spotlight-0.4.0-windows-x64.zip)** (29 MB, Windows 10/11 x64)

1. Download the zip and extract it.
2. Double-click **Install Spotlight.cmd** (no administrator rights needed).
3. Press **Alt+Space** to open Spotlight (Alt+Shift+Space if another app such as PowerToys Run already uses Alt+Space).

To run it without installing, start `bin\spotlight.exe` from the extracted folder. The exe needs the GTK files that come with it, so keep the folder together.

Built by the [Windows build workflow](../.github/workflows/windows.yml) on GitHub Actions (MSYS2 UCRT64, GTK 4). SHA-256 checksum: [Spotlight-0.4.0-windows-x64.zip.sha256](Spotlight-0.4.0-windows-x64.zip.sha256).

Features that rely on KDE Plasma or Linux services (KWin window control, Klipper history, MPRIS, portals, ending processes) are not available on Windows. See README.txt inside the zip.
