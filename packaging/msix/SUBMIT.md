# Putting EdgeLink in the Microsoft Store

Once EdgeLink is in the Store, Windows users install it with no
“Windows protected your PC” warning, and updates arrive automatically.
Microsoft signs the package for us, so it costs nothing.

## 1. Create your developer account (once, free)
1. Go to **https://storedeveloper.microsoft.com** and choose **Individual developer**.
2. Sign in with your Microsoft account. Verify your identity with a government ID and a selfie when asked.
3. When it's approved, you land in **Partner Center** (partner.microsoft.com/dashboard).

## 2. Reserve the name
Partner Center › **Apps and games** › **New product** › **MSIX or PWA app** › name **EdgeLink** › **Reserve product name**.

## 3. Copy the app identity
In the new product, open **Product management › Product identity**. Copy these three values into
`packaging/msix/identity.env`:

```
MSIX_NAME=<Package/Identity/Name>
MSIX_PUBLISHER=<Package/Identity/Publisher, starts with CN=>
MSIX_PUBLISHER_DISPLAY=<Package/Properties/PublisherDisplayName>
```

The same page shows the **Store ID** (12 characters, starts with 9). Keep it for step 6.

## 4. Build the Store package (on the Mac)
```
./package-msix.sh --store
```
This makes `dist/EdgeLink.msix`. It's unsigned on purpose, because the Store signs it.

## 5. Submit
In the product, click **Start your submission**:
- **Pricing and availability:** Free; markets: all (or choose).
- **Properties:** category **Productivity** (or Utilities & tools); privacy policy URL
  `https://akashsinghtkd.github.io/edgelink/privacy.html`; website and support contact from `STORE_LISTING.md`.
- **Age ratings:** fill in the questionnaire (no violence, no user-generated content, no purchases) → usually “3+”.
- **Packages:** upload `dist/EdgeLink.msix`. Device family: Desktop.
- **Store listings › English:** paste the description, features, “What's new” and search terms from `STORE_LISTING.md`.
  Add at least one screenshot (1366×768 or larger) of the EdgeLink window on Windows, plus the logos if asked.
- **Submission options › restricted capabilities:** paste the **runFullTrust** justification from `STORE_LISTING.md`.
  Paste the **Notes for certification** text there as well.
- Click **Submit for certification**. It usually takes 1–3 working days. Microsoft emails you the result.

## 6. Show it on the website
When the app is live, open `website/main.js` and put the Store ID into the config:

```js
  storeId: "9XXXXXXXXXXX",
```

Push it. The Windows card then shows **Get it from Microsoft Store** first, with the installer as a second choice.
Until then, the website only shows the installer.

## Updates later
Raise `version` in `Cargo.toml` (for example 0.8.0), run `./package-msix.sh --store`, and in Partner Center
choose **Update** on the submission, upload the new package, edit “What's new”, and submit.
The Store version must always go up.

## Testing a package on your own PC first (optional)
`./package-msix.sh` (no `--store`) builds `dist/EdgeLink-test.msix`, signed with a test certificate. On the PC,
in an admin PowerShell, trust `EdgeLink-test.cer` (`Import-Certificate -FilePath EdgeLink-test.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople`),
then run `Add-AppxPackage -Path EdgeLink-test.msix`.
Uninstall it before installing the Store version: both are called EdgeLink.
