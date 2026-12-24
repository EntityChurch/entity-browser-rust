# tools/nsis — one NSIS header the build image's NSIS is too old to carry

`Include/Win/RestartManager.nsh` is NSIS's own header, unmodified, from the NSIS source at tag
`v311` (`https://github.com/kichik/nsis`, `Include/Win/RestartManager.nsh`), sha256
`67149978412da9b283e2e1abe48a360093df9caf6363373e2cabe463978b7c0e`.

**Why it is here.** Tauri's NSIS installer template includes it, and NSIS added it in 3.10; the build
image is Debian bookworm, whose `nsis` is 3.08. Tauri runs `makensis` from `PATH` with `NSISDIR` removed, so
`make dist DIST_OS=windows` puts `./makensis` first on `PATH` (the Makefile's `DIST_NSIS_PREP`): the image's
makensis with `Include/` here as an include path. It does nothing once the image's NSIS has the header, and
then this directory can go.

**Licence.** NSIS header files are under the zlib/libpng licence:

> This software is provided 'as-is', without any express or implied warranty. In no event will the
> authors be held liable for any damages arising from the use of this software.
>
> Permission is granted to anyone to use this software for any purpose, including commercial
> applications, and to alter it and redistribute it freely, subject to the following restrictions:
>
> 1. The origin of this software must not be misrepresented; you must not claim that you wrote the
>    original software. If you use this software in a product, an acknowledgment in the product
>    documentation would be appreciated but is not required.
> 2. Altered source versions must be plainly marked as such, and must not be misrepresented as being
>    the original software.
> 3. This notice may not be removed or altered from any source distribution.

Copyright (C) 1999-2025 NSIS Contributors.
