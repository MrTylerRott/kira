# Advanced configuration

## Additional conditions

They apply together with the selected mode. If one is violated, connections are blocked.

- **Require a VPN**: the default route must use a VPN interface, optionally a specific one.
- **Trusted networks**: recognised by the gateway's hardware address and IP, by interface name, or by address range. The Wi-Fi name is not used: anyone can reuse it, and current Windows and macOS versions give it only to programs with location access.
- **Allowed and blocked addresses**: IPv4, IPv6 and CIDR.
- **Ask when the country or address changes**: connections wait for your approval.
- **Watch DNS**: with trusted servers listed, any other server blocks connections. Without a list, any change waits for approval.
- **Provider's own countries**: respects the lists published by the providers.

## If the network cannot be verified

- **Fail Closed** (recommended): protected requests do not go out.
- **Fail Open**: requests go out during and after a failed check, even from a network that breaks your rules. A *known* violation still blocks.

## Timing

| Setting | Default | Range |
|---|---|---|
| Successful checks in a row | 1 | 1 to 5, each from a different site |
| Delay before returning | none | up to 5 minutes |
| Wait for an answer | 5 s | 2 to 20 s |
| Check without events | every 5 min | 1 to 60 min |
| Trust the last check | 10 min | 1 to 60 min; after twice this time requests wait for a new check |

**What counts as a network change**: any system event, or address/interface/gateway/proxy (default), or interface and gateway only.

## Rules for one connection

In **Connections**, open a connection and choose **Common**, **Own**, **Not protected** or **Blocked**. The rules in effect are written out in plain words. Two accounts of the same provider are two connections and can have different rules. Trusted networks, addresses, VPNs and DNS servers are shared lists.

## Own proxy

A connection can have its own `http://` or `socks5://` proxy. Kira then verifies the country behind that proxy. Proxies with a password are not stored, because the settings file is not encrypted.
