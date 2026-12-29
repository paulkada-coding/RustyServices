# Logo

A window from which other tools hang, as in a tree: what Windows splits across many consoles, in one place. Amber on slate.

| File | Used for |
|---|---|
| `rustywinadmin.svg` | The drawing, from 32 px up |
| `rustywinadmin-small.svg` | A simpler drawing for 16 to 24 px |
| `rustywinadmin.ico` | The programs and the installer: 16, 20, 24, 32, 40, 48, 64, 128 and 256 px |
| `rustywinadmin-256.png` | Where an SVG is not accepted |

`hide-windows.svg` is not part of the logo: it is the icon of the button "Hide Windows", drawn for this app. Its three squares and a cross in place of the fourth recall
the logo of Windows, a trademark of Microsoft, only to say what the button is about.

Edit only the two SVG files of the logo, then make the others again. It needs only the Edge that comes with Windows:

```
powershell -ExecutionPolicy Bypass -File tools\logo\build.ps1
```

The SVG files must stay simple, without filters, CSS or text: the app draws them with `resvg`.

The logo is an original drawing and has the same licence as the project, [GPL-3.0-or-later](../LICENSE).
