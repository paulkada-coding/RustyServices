# Logo

A gear with a clock face: services run by themselves, tasks at a set time.

| File | Used for |
|---|---|
| `rustyservices.svg` | The drawing, from 32 px up |
| `rustyservices-small.svg` | A simpler drawing for 16 to 24 px |
| `rustyservices.ico` | The programs and the installer: 16, 20, 24, 32, 40, 48, 64, 128 and 256 px |
| `rustyservices-256.png` | Where an SVG is not accepted |

`hide-windows.svg` is not part of the logo: it is the icon of the button "Hide Windows", drawn for this app. Its three squares and a cross in place of the fourth recall
the logo of Windows, a trademark of Microsoft, only to say what the button is about.

Edit only the two SVG files of the logo, then make the others again. It needs only the Edge that comes with Windows:

```
powershell -ExecutionPolicy Bypass -File tools\logo\build.ps1
```

The SVG files must stay simple, without filters, CSS or text: the app draws them with `resvg`.

The logo is an original drawing and has the same licence as the project, [GPL-3.0-or-later](../LICENSE).
