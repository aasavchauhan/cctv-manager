# Security

This app holds camera logins, so problems here matter.

**Please do not open a public issue for a security problem.** Use "Report a vulnerability" on the Security tab of this repository. Only the maintainers can read it.

## How logins are kept

- Android: encrypted with a key in the phone's key store. Backups leave them out.
- Windows: encrypted with Windows DPAPI for your Windows account.
- Logins go only to your own cameras, as a digest and never as plain text. Cameras that support it are reached over TLS.

## How family invites work

- Each person gets a login of their own on the recorder, in the group that may only watch. The owner's password is never shared.
- The invite is a link. Everything after the `#` stays on the phone that opens it, and the web page behind it loads nothing else.
- The login inside is encrypted (AES-GCM) with a key made from the 6-digit code (PBKDF2, 300,000 rounds).
- "Last seen" and the activity list come from the recorder's own login log. The invite tells people about it.

## Known limits

- A 6-digit code slows a stranger down but does not stop someone determined who has the link. They would also need to be on your network. If a link got into the wrong hands, remove that person in the app.
- The watch-only rule is enforced by the recorder, not only by the app. How well depends on the recorder's software.
- Cameras use certificates they made themselves, so the app encrypts the connection but cannot prove that the device is really your camera.
- Some recorders only offer unencrypted video. Use them on your own network or through a VPN. Do not open their ports to the internet.
