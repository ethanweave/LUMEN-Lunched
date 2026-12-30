# Third-Party Notices

LUMEN Launcher includes or builds upon the following software.

## Application dependencies

| Component | License | Copyright / Project |
| --- | --- | --- |
| React / React DOM | MIT | Meta Platforms, Inc. and affiliates |
| Tauri 2 / `@tauri-apps/api` | MIT or Apache-2.0 | Tauri Programme within The Commons Conservancy |
| `tauri-plugin-dialog` | MIT or Apache-2.0 | Tauri Programme within The Commons Conservancy |
| `tauri-plugin-process` | MIT or Apache-2.0 | Tauri Programme within The Commons Conservancy |
| `tauri-plugin-single-instance` | MIT or Apache-2.0 | Tauri Programme within The Commons Conservancy |
| `tauri-plugin-updater` | MIT or Apache-2.0 | Tauri Programme within The Commons Conservancy |
| Wry | Apache-2.0 OR MIT | Tauri contributors |
| Tao | Apache-2.0 | Tauri contributors |
| Tailwind CSS | MIT | Tailwind Labs, Inc. |
| Lucide / `lucide-react` | ISC | Lucide Contributors and Feather contributors |
| Serde / `serde_json` | MIT or Apache-2.0 | Serde contributors |
| Reqwest | MIT or Apache-2.0 | Sean McArthur |
| Tokio | MIT | Tokio contributors |
| `futures-util` | MIT or Apache-2.0 | futures-rs contributors |
| `sha1` / `sha2` | MIT or Apache-2.0 | RustCrypto Developers |
| `zip` | MIT | zip-rs contributors |
| `regex` | MIT or Apache-2.0 | The Rust Project Developers |
| `native-tls` | MIT or Apache-2.0 | Steven Fackler |
| `oauth2` | MIT or Apache-2.0 | oauth2-rs developers |
| `keyring` | MIT or Apache-2.0 | keyring-rs contributors |
| `open` | MIT | Sebastian Thiel |
| Microsoft WebView2 SDK / `WebView2Loader.dll` | Microsoft WebView2 SDK License | Microsoft Corporation |

The complete ISC license text for Lucide is included at
`licenses/Lucide-ISC.txt`. The portable release also includes the generated
license corpus at `licenses/THIRD-PARTY-LICENSES.txt`, which lists the exact
locked Rust and frontend packages and reproduces their upstream license texts.

## Transitive Rust dependencies

`lumen-launcher.exe` also statically links transitive Rust crates pinned by
`src-tauri/Cargo.lock`. The published Cargo metadata for those crates uses the
following license families: Apache-2.0, BSD-2-Clause, BSD-3-Clause, BSL-1.0,
CC0-1.0, MIT, MIT-0, MPL-2.0, Unlicense, Unicode-3.0, Zlib, and 0BSD. Each
crate remains governed by its own published license and copyright notices;
the exact crate name, version, source, and license expression are recorded in
Cargo.lock and crates.io metadata.

## WebView2 loader

`WebView2Loader.dll` version 1.0.3800.47 is redistributed unmodified from the
Microsoft WebView2 SDK. Copyright (C) Microsoft Corporation. All rights
reserved. The full license is included at
`licenses/Microsoft-WebView2-LICENSE.txt`.

## MPL-2.0 source code

The locked packages `cssparser 0.38.0`, `cssparser-macros 0.7.1`,
`dtoa-short 0.3.5`, `option-ext 0.2.0`, and `selectors 0.41.0` are distributed
under MPL-2.0. Corresponding Source Code Form for each exact version is
available from its crates.io source archive:

- `https://crates.io/api/v1/crates/cssparser/0.38.0/download`
- `https://crates.io/api/v1/crates/cssparser-macros/0.7.1/download`
- `https://crates.io/api/v1/crates/dtoa-short/0.3.5/download`
- `https://crates.io/api/v1/crates/option-ext/0.2.0/download`
- `https://crates.io/api/v1/crates/selectors/0.41.0/download`

## System fonts

LUMEN uses installed Windows system fonts, including Segoe UI Variable, Microsoft YaHei UI, Cascadia Code, and system fallbacks. No font files are bundled or redistributed with the application.

## On-demand Java Runtime

LUMEN does not bundle a Java Runtime. When an instance requires a version that is not already available, LUMEN downloads the matching Windows x64 Runtime from Mojang's official Runtime Manifest and verifies its declared SHA-1 checksums and sizes before extraction. If Mojang has no matching component, LUMEN falls back to the official Eclipse Adoptium API and verifies the SHA-256 checksum before extraction. Eclipse Temurin is distributed under GPLv2 with the Classpath Exception. Provider license files remain inside the installed Runtime directory and are not replaced by this notice.

## On-demand loaders and mod services

LUMEN does not bundle Fabric Loader, Quilt Loader, Forge, Minecraft mods, modpacks, or their libraries. When a user installs a loader, mod, or Modrinth modpack, the corresponding files are downloaded from the official Fabric Meta / Maven, Quilt Meta / Maven, Forge Maven, and Modrinth API / CDN endpoints. Those files remain subject to their respective licenses. Imported `.mrpack` archives are supplied by the user. Downloaded files remain in the user's local data directory and can be removed through LUMEN or the filesystem.

## LUMEN assets

The LUMEN name, application icons, and favicon were created for this project. No third-party image assets are included.
