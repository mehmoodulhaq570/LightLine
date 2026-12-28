LightLine for Linux

Run it:          ./lightline [file or folder]

To have it in your applications menu, copy these files:

    install -Dm755 lightline         ~/.local/bin/lightline
    install -Dm644 lightline.desktop ~/.local/share/applications/lightline.desktop
    install -Dm644 lightline.png     ~/.local/share/icons/hicolor/256x256/apps/lightline.png

~/.local/bin has to be in your PATH. Delete the three files to remove
LightLine; its settings are in ~/.config/lightline.

It needs X11 or Wayland and a font, which every desktop has. File dialogs
need xdg-desktop-portal, which GNOME, KDE and others install.
