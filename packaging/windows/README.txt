Spotlight for Windows
=====================

Install
  Double-click "Install Spotlight.cmd". It copies Spotlight to
  %LOCALAPPDATA%\Programs\Spotlight, adds a Start Menu entry, turns on
  start-at-login and starts Spotlight in the background. No administrator
  rights are needed.

  Portable use: run bin\spotlight.exe from this folder instead.

Use
  Alt+Space          open or hide Spotlight
                     (Alt+Shift+Space when another app already owns Alt+Space,
                     for example PowerToys Run)
  Type               search Start Menu apps, files in your user folder,
                     calculator, notes, snippets, emoji, colors, ...
  Esc                hide

Command line (bin\spotlight.exe)
  --background       start hidden, ready for the shortcut
  --quit             close the running Spotlight
  --quick-note       open a quick note
  --autostart / --no-autostart   turn start-at-login on or off

Data
  %APPDATA%\Spotlight

Not available on Windows
  Features built on KDE Plasma and Linux services: KWin window and virtual
  desktop control, Klipper clipboard history, MPRIS media controls, desktop
  portal screenshots, ending processes, and the C++ calendar/PIM helpers.
  Tools that call Linux command-line programs (vips, ffmpeg, gpg, git, docker,
  python3, ...) work only when those programs are installed and on PATH.

Uninstall
  powershell -ExecutionPolicy Bypass -File "%LOCALAPPDATA%\Programs\Spotlight\uninstall.ps1"
  Add -RemoveData to also delete %APPDATA%\Spotlight.
