# Network architecture

```
request ──► permit? ──► gateway on 127.0.0.1 ──► (your proxy) ──► server
                             │  ▲
          network event ──► state: epoch, network, rules
                             │
                        cut what is no longer allowed
```

## The gateway

A `CONNECT` proxy on `127.0.0.1` with a random port and a random secret for every start. Kira's own clients and the Claude Code process it starts are pointed at it. HTTPS is not decrypted and no certificates are installed: the gateway sees which connection it is, which server it goes to and how many bytes pass.

A race between "allowed" and "the network has just changed" is closed by order. A connection is first written to the list of live connections and then asks again, under the same lock that the blocking sweep uses.

After connecting, the gateway compares the local address of the socket with the verified route. A connection that left another way, for example past a split tunnel, is closed.

## State

Every network change increases an epoch number. A check remembers the number it started with. If the number has changed, its answer is thrown away and opens nothing. A check that crashes counts as a failure.

On a system event the order is: block, cut, then verify. Kira does not wait for the external check before blocking.

## Where events come from

| | Windows | macOS | Linux |
|---|---|---|---|
| Routes, addresses, interfaces | `NotifyRouteChange2`, `NotifyIpInterfaceChange`, `NotifyUnicastIpAddressChange` | `PF_ROUTE` socket | netlink |
| Proxy settings | registry notification | read on every event and every 2 s | environment |
| Interface, gateway, DNS | `GetAdaptersAddresses` | `SCDynamicStore`, `getifaddrs` | `/sys/class/net`, `/proc/net`, `resolv.conf` |
| Gateway hardware address | `GetIpNetTable2` | routing table | `/proc/net/arp` |

An event only wakes the monitor. What decides is the difference between two snapshots of the route, computed without sending a packet. Snapshots are also compared every 2 seconds, which covers missed events and DNS changes. A gap of more than 15 seconds means the computer slept, and the previous check is not trusted.

## Differences between systems

- A VPN is recognised by interface type. On Windows, TAP adapters look like ordinary network cards, so Kira checks that there is no hardware behind them and reads the driver description.
- On macOS, `utun` interfaces also exist without a VPN. They count only when they carry a real address, and a rule requires the route itself to go through them.

## IPv4 and IPv6

They are verified separately. If one breaks the rules or is unknown, connections use only the other. IPv6 is never disabled in the system.
