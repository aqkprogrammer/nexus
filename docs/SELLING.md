# Selling NEXUS

The app has a 14-day trial, license keys through [Polar](https://polar.sh) and signed updates. Each needs values only the owner can create. Until they are set, builds are unlocked and never check for updates.

## What customers get

| | Trial | After the trial | Licensed |
| --- | --- | --- | --- |
| Scan, What Changed, alerts, monitoring, dry runs | Yes | Yes | Yes |
| Undo | Yes | **Yes** | Yes |
| Remove files, uninstall, empty Trash | Yes | No | Yes |

A license locks only when Polar itself says it is no longer valid. Being offline, server errors and Wi-Fi login pages change nothing. It is checked weekly.

## 1. Polar

1. Create an organization, and a product at your price.
2. Add a **License Keys** benefit. Set the activation limit, for example 2 Macs, and let customers manage activations.
3. Note the organization ID, the benefit ID, a checkout link and the customer portal link.

Practise in [Polar's sandbox](https://sandbox.polar.sh) first. Build with its IDs and the sandbox API address:

```bash
NEXUS_POLAR_API=https://sandbox-api.polar.sh NEXUS_POLAR_ORG=<org> NEXUS_POLAR_BENEFIT=<benefit> pnpm tauri build
```

## 2. Update signing key

Run this yourself, choose a strong password, and back up the file and password somewhere safe. **If you lose either, existing customers can never be updated. If someone else gets them, they can ship code to your customers.** Never commit it.

```bash
pnpm tauri signer generate -w ~/.tauri/nexus.key
```

## 3. Apple

Join the [Apple Developer Program](https://developer.apple.com/programs/), create a **Developer ID Application** certificate, export it as `.p12`, and make an app-specific password.

## 4. GitHub

Create an environment named `release`. Restrict it to tags, and require your own approval if your plan allows it.

| Variable | Value |
| --- | --- |
| `NEXUS_POLAR_ORG`, `NEXUS_POLAR_BENEFIT` | IDs from Polar |
| `NEXUS_BUY_URL`, `NEXUS_PORTAL_URL` | Checkout and customer portal links, https only |
| `NEXUS_UPDATE_URL` | `https://github.com/<owner>/<repo>/releases/latest/download/latest.json` |
| `NEXUS_UPDATE_PUBKEY` | Contents of `nexus.key.pub` |
| `RELEASE_REPO` | Optional: a separate public repository for downloads |

| Secret | Value |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | From step 2 |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` | Base64 of the `.p12`, and its password |
| `APPLE_SIGNING_IDENTITY` | `Developer ID Application: …` |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | For notarization |
| `RELEASE_TOKEN` | Only with `RELEASE_REPO`: a token that can write releases there |

Updates download without signing in, so they need a **public** repository. To keep the source private, publish to a separate public one with `RELEASE_REPO`.

## 5. Ship

Set the same version in `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, then push a tag such as `v1.0.0`. The workflow refuses to run with anything missing, and leaves a **draft** to try on another Mac. Customers see it once you publish.

## Before charging

- **License for the source.** While the source is public, anyone can build an unlocked copy.
- **Name.** Check that NEXUS is clear to use. Settle the bundle identifier too: changing it later loses customers' data and permissions.
- **Privacy policy, terms and refunds.** Activation sends the key and Mac model to Polar, and update checks reach the download host.

## Limits

The check runs on the customer's Mac, so someone determined can bypass it or reset the trial. That is a deliberate trade for never locking out people who paid.

## Tests

`e2e/sales.sh <debug-binary> <new-folder>` runs the real app against stand-ins: trial, keys, refunds, outages, and tampered, wrongly signed and older updates.
