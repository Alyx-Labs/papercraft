# Google Play Console — Data Safety & App Access Draft (`ink.papercraft.app`)

Use this draft when filling out the **App content -> Data safety** and **Privacy policy** forms in Google Play Console.

## 1. Data Collection & Sharing Summary

- **Does your app collect or share any of the required user data types?**  
  **No.** Alyx Labs does not collect, process, store, or share any user data, analytics, diagnostics, or device identifiers.
- **Is all of the user data collected by your app encrypted in transit?**  
  Not applicable (no data collected by the developer).
- **Do you provide a way for users to request that their data is deleted?**  
  Not applicable (all notebooks live locally on the user's device or on a user-managed self-hosted server).

## 2. Permissions Justification

- **`android.permission.INTERNET`:**  
  Used exclusively when the user voluntarily configures a self-hosted `papercraft-server` URL in the app's Profile & Server Sync settings to synchronize notebooks across their own devices.
- **`network_security_config.xml` (`cleartextTrafficPermitted="true"`):**  
  Permits connecting over plain HTTP when the user explicitly enters a local LAN IP (e.g. `192.168.x.x:8787`) or an encrypted mesh VPN address for their own self-hosted sync server. If Play Console flags cleartext traffic, document that it is restricted to user-configured self-hosted server endpoints and that no developer telemetry or third-party HTTP endpoints exist.

## 3. Target Audience & Content Rating

- **Category:** Productivity / Art & Design
- **Contains ads:** No
- **In-app purchases:** No
- **Account creation required:** No (100% usable offline without an account)
- **Privacy Policy URL:** `https://papercraft.ink/privacy` *(REPLACE_WITH_HOSTED_PRIVACY_POLICY_URL)*
