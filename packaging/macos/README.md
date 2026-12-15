# macOS distribution

Build the disk image on a Mac with the Xcode command line tools and Rust 1.85.0.

```sh
packaging/macos/build.sh
```

The script writes `dist/macos/OpenPnP-<version>-macos-<architecture>.dmg` for
the local toolchain architecture. It uses `VERSION.txt` for the bundle version.
Pass an output directory as the first argument to stage the image elsewhere.

Open the disk image and drag `OpenPnP.app` to Applications. Launch OpenPnP from
Applications to open the desktop window. The same bundle contains the CLI.

```sh
/Applications/OpenPnP.app/Contents/MacOS/openpnp --help
```

To upgrade, replace the previous `OpenPnP.app`. To uninstall, move the app to
the Trash. Machine data under `~/.openpnp2` and jobs stored outside the app are
separate from the installation and remain in place. Live camera capture needs
FFmpeg discoverable by OpenPnP.

Local builds use ad hoc signing. For download distribution, set
`OPENPNP_MACOS_SIGN_IDENTITY` to the Developer ID Application identity and
`OPENPNP_MACOS_NOTARY_PROFILE` to a keychain profile prepared for `notarytool`.
The script signs the application and image, submits the image for notarization,
and staples and validates the ticket. [Apple distribution documentation](https://developer.apple.com/documentation/xcode/packaging-mac-software-for-distribution)

GitHub release builds use the repository secrets `MACOS_DISTRIBUTION_P12_BASE64`,
`MACOS_DISTRIBUTION_P12_PASSWORD`, `MACOS_DISTRIBUTION_IDENTITY`,
`MACOS_NOTARY_KEY_BASE64`, `MACOS_NOTARY_KEY_ID`, and `MACOS_NOTARY_ISSUER`.
The identity must be a Developer ID Application certificate. The notarization
credentials are an App Store Connect team API private key, its key ID, and its issuer ID.

Run the install, startup, upgrade, and uninstall smoke test from a graphical
macOS login session. It stages the app in a temporary directory, opens a desktop
window through Launch Services, runs the CLI against a legacy XML job and machine
configuration, and checks that upgrade and removal preserve those files.

```sh
packaging/macos/verify.sh OpenPnP-2.6.11-macos-arm64.dmg OpenPnP-2.6.12-macos-arm64.dmg
```

To test replacement of a legacy installation, pass its `OpenPnP.app` as the
first argument. The smoke test copies the legacy app into its temporary
directory and launches the Rust replacement. In headless CI, set
`OPENPNP_MACOS_SKIP_WINDOW_SMOKE=1` to run the disk image, CLI, and data
preservation checks without a WindowServer session.
