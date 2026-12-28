# Security

This app holds camera logins, so problems here matter.

**Please do not open a public issue for a security problem.** Use "Report a vulnerability" on the Security tab of this repository. Only the maintainers can read it.

## How logins are kept

- Android: encrypted with a key in the phone's key store. Backups leave them out.
- Windows: encrypted with Windows DPAPI for your Windows account.
- Logins go only to your own cameras, as a digest and never as plain text. One exception: when you invite someone, the new password of that person goes to the recorder over TLS, because recorders accept it only that way.
- Cameras that support it are reached over TLS. Once a device was reached over TLS, the app never goes back to an open connection by itself.
- Cameras make their own certificates, so nobody can vouch for them. The app remembers the certificate from the first sign-in. If another one shows up later, it stops before sending a login and asks you.

## How family invites work

- Each person gets a login of their own on the recorder, in the group that may only watch. The owner's password is never shared.
- The invite is a link. Everything after the `#` stays on the phone that opens it, and the web page behind it loads nothing else.
- The login inside is encrypted (AES-GCM) with a key made from an 8-character code (PBKDF2, 600,000 rounds). The rest of the link is protected against changes with the same key. Whoever forwards the message can see the link, so tell the code in another way.
- The invite carries the certificate of the recorder, so the invited person is protected from the first moment.
- Invites only work with addresses inside a home network or a VPN.
- "Last seen" and the activity list come from the recorder's own login log. The invite tells people about it.

## Known limits

- Invites made with version 1.0 used a 6-digit code, which a determined person with the link can guess. Open "Show the invite again" to get a new link with a longer code. If a link got into the wrong hands, remove that person in the app.
- The watch-only rule is enforced by the recorder, not only by the app. How well depends on the recorder's software.
- The very first sign-in to a device cannot be checked. Do it on your own network.
- Some recorders only offer unencrypted video. Use them on your own network or through a VPN. Do not open their ports to the internet.
