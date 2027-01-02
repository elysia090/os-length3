# everyday

What a person sees and touches of a program: its look, its window, its
terminal. Each part stands alone, depends on nothing outside its folder, and
knows neither the guest that drew something nor the page that shows it.

| Folder | What it does | Who uses it |
| --- | --- | --- |
| [`look/`](look/README.md) | Holds a person's changes to a stylesheet's values, so whatever they write leaves the face readable and working | Why's appearance settings |
| [`surface/`](surface/README.md) | Draws one guest window on a canvas and hands back presses and resizes | Pages that embed a guest window: `ricebox/everyday` in the npm package |
| [`terminal/`](terminal/README.md) | Reads what programs write to a terminal and draws it | The starter page, Why's Prompt and its system console |
| [`desktop/`](desktop/README.md) | Checks a native Wayland session against what ordinary clients need of it | By hand; no desktop ships |

There is no compositor here and none is planned: ordinary windows and panels
are for existing Wayland components, and only a connection proven to be
missing is to be added. How a guest's own compositor reaches `surface/` is
shown by [its test](surface/test/wayland/README.md).

```sh
node --test "ricebox/everyday/**/*.test.ts"
```
