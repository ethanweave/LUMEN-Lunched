# Third-Party Notices

LUMEN Launcher bundles or builds upon the following open-source software.

## Runtime dependencies

| Component | License | Copyright / Project |
| --- | --- | --- |
| Manrope Variable | SIL Open Font License 1.1 | Copyright 2019 The Manrope Project Authors |
| Noto Sans SC Variable | SIL Open Font License 1.1 | Copyright Google Inc. |
| Lucide / lucide-react | ISC License | Copyright Lucide Contributors and Feather contributors |
| React / React DOM | MIT License | Copyright Meta Platforms, Inc. and affiliates |
| Tauri 2 | MIT License or Apache License 2.0 | Copyright Tauri Programme within The Commons Conservancy |
| tauri-plugin-single-instance | MIT License or Apache License 2.0 | Copyright Tauri Programme within The Commons Conservancy |
| tauri-plugin-dialog | MIT License or Apache License 2.0 | Copyright Tauri Programme within The Commons Conservancy |
| Wry / Tao | MIT License or Apache License 2.0 | Tauri contributors |
| Tailwind CSS | MIT License | Copyright Tailwind Labs, Inc. |
| Serde / serde_json | MIT License or Apache License 2.0 | Copyright Serde contributors |
| Reqwest | MIT License or Apache License 2.0 | Copyright Sean McArthur |
| Tokio | MIT License | Copyright Tokio Contributors |
| futures-util | MIT License or Apache License 2.0 | Copyright futures-rs contributors |
| sha1 | MIT License or Apache License 2.0 | Copyright RustCrypto Developers |
| sha2 | MIT License or Apache License 2.0 | Copyright RustCrypto Developers |
| zip-rs | MIT License | Copyright zip-rs contributors |
| regex | MIT License or Apache License 2.0 | Copyright The Rust Project Developers |
| native-tls | MIT License or Apache License 2.0 | Copyright Steven Fackler |
| oauth2 | MIT License or Apache License 2.0 | Copyright The oauth2-rs Developers |
| keyring | MIT License or Apache License 2.0 | Copyright keyring-rs contributors |
| open | MIT License | Copyright Sebastian Thiel |

The full license texts for Manrope, Noto Sans SC, and Lucide are included in the
`licenses/` directory of the portable distribution.

## On-demand Java Runtime

LUMEN does not bundle a Java Runtime. When an instance requires a version that is
not already available on the machine, LUMEN downloads the matching Windows x64
JRE from the official Eclipse Adoptium API and verifies its SHA-256 checksum
before extraction. Eclipse Temurin is distributed under the GPLv2 with the
Classpath Exception; its own license files are retained inside the installed
Runtime directory.

## On-demand loaders and mod services

LUMEN does not bundle Fabric Loader, Quilt Loader, Minecraft mods, modpacks, or
Java libraries for them. When the user installs a loader, mod, or Modrinth
modpack, files are downloaded from the official Fabric Meta / Maven, Quilt Meta /
Maven, and Modrinth API / CDN endpoints and are subject to the licenses of their
respective projects. Imported local `.mrpack` archives are supplied by the user.
Downloaded files remain in the user's local data directory and can be removed
through LUMEN or the filesystem.

## Local asset generation

The original voxel artwork in `public/art/` was rendered locally using Three.js
(MIT License), Playwright Core (Apache License 2.0), and Microsoft Edge on
Windows. Generation source is provided in `art-source/`. No third-party artwork
or runtime image URLs are included in the desktop application.
