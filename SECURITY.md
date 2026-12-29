# Security

This app holds camera logins, so problems here matter.

**Please do not open a public issue for a security problem.** Use "Report a vulnerability" on the Security tab of this repository. Only the maintainers can read it.

## How logins are kept

- Android: encrypted with a key in the phone's key store. Backups leave them out.
- Windows: encrypted with Windows DPAPI for your Windows account.
- Logins go only to your own cameras, as a digest and never as plain text. One exception: when you invite someone, the new password of that person goes to the recorder over TLS, because recorders accept it only that way.
- A login that the device refused is not sent again by itself. Most devices lock themselves after a few wrong tries.
- For each connection the app tries TLS first. Video and the camera protocol often use other ports, and many devices have no TLS there. Once a port was reached over TLS, the app never goes back to an open connection on it by itself.
- Cameras make their own certificates, so nobody can vouch for them. The app remembers the certificate from the first sign-in. If another one shows up later, it stops before sending a login and asks you.
- Some older devices use certificates that current software can no longer check completely. The app still notices when such a certificate changes, but somebody on your network could copy it. Without TLS there is nothing to compare.
- To find cameras, the app asks the devices on your network whether they are a camera. It sends no login for this.

## How family invites work

- Each person gets a login of their own on the recorder, in the group that may only watch. The owner's password is never shared.
- The invite is a link. Everything after the `#` stays on the device that opens it, and the web page behind it loads nothing else.
- The login inside is encrypted (AES-GCM) with a key made from an 8-character code (PBKDF2, 600,000 rounds). The rest of the link is protected against changes with the same key, but it is not encrypted: the names of the cameras, the name and user name of the person, and the address of the recorder at home. Whoever sees the message can read those, so tell the code in another way.
- The invite carries the mark of the recorder's certificate, so the invited person notices another device from the first moment. This covers the parts that use TLS.
- Invites only work with addresses inside a home network or a VPN.
- The app does not show who watched and when, because recorders do not write down every login. A recorder may keep its own list.

## Known limits

- Invites made with version 1.0 used a 6-digit code, which a determined person with the link can guess. A new link does not help, because the old one keeps working. Remove the person and invite them again: that makes a new password. You must be on your home network for this.
- The watch-only rule is enforced by the recorder, not only by the app. How well depends on the recorder's software.
- The very first sign-in to a device cannot be checked. Do it on your own network.
- Some recorders only offer unencrypted video. Use them on your own network or through a VPN. Do not open their ports to the internet.
- A camera without encryption cannot prove who it is. On a network you do not know, close the app or turn on your VPN first.

## Is my download the real one?

Get the apps only from the [Releases page](../../releases) of this project. Copies from other places may have been changed.

Android checks updates by itself: a new version installs over the old one only when it was made with the same key. If your phone refuses an update, or tells you to remove the app first, stop and look at where the file came from. The SHA-256 fingerprint of the key is

    8cfd5db77451fef90ba6a3d93155d5640dc2a65333bf0674d86b586ea6f2a26b

Only the newest version gets fixes. The apps do not look for new versions by themselves.
