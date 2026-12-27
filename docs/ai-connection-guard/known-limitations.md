# Known limitations

## What the guard does not promise

- It is not a VPN, a firewall or an anonymity tool, and it does not change your address.
- It controls Kira and the programs Kira starts. It does not see your browser or other applications.
- It cannot take back data that was already sent. Bytes already handed to the system when a change is detected may still leave.
- It depends on how fast the system reports a change. Kira measures the time from the event to the block, not from the physical change.
- The country comes from a database and may be wrong. A region inside a country is not determined.
- Provider and ASN of your network are not shown: the bundled database does not contain them.

## Outside the gateway

- **The external address check** connects directly, because it has to run while everything else is blocked. It follows the same rules: it never runs in Local only mode unless you press the button.
- **DNS lookup of a website you ask Kira to open** may go to the system resolver directly. It does not happen when that connection is blocked.

## Emergency stop

It covers AI services and Kira's own background calls. Searching for and downloading models still works, because it happens only when you ask. Use Local only mode to block that too.

## What has been tested

| | Linux | Windows | macOS |
|---|---|---|---|
| Rules, gateway, cancelling, simulations | automatic tests | code check only | code check only |
| Real change of the system route | yes, in a container | an earlier version of the code | an earlier version of the code |
| The real Claude Code program through the gateway | yes | no | no |
| Real VPN and Wi-Fi switching, real sleep | no | no | no |

## Partial control

- **Ollama cloud models**: Kira can withhold a request and drop the answer, but Ollama makes the connection.
- **Sign-in pages** open in your browser.
- **PAC scripts** are not executed. Kira connects directly and says so.
- **Local proxies** (a VPN client that works as a proxy on `127.0.0.1`): Kira cannot tell where the proxy sends traffic, so VPN rules treat it as not verified. Country rules work, because the check goes through the same proxy.

## DNS

Kira watches the DNS servers configured in the system. It does not see where queries really go, so this is monitoring, not DNS leak protection.

## System-level filter

Not included. On Windows it needs the Windows Filtering Platform with administrator rights, through a service or an elevated process. On macOS it needs a Network Extension: an entitlement and signing with a paid Apple developer account. See [Windows Filtering Platform](https://learn.microsoft.com/en-us/windows/win32/fwp/windows-filtering-platform-start-page) and [Network Extension](https://developer.apple.com/documentation/networkextension).

## Linux

The guard works on Linux too. It reads the proxy from environment variables, not from the desktop settings. Switching a real VPN or Wi-Fi network has not been tested there.
