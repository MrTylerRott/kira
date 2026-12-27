# Protection modes

| Mode | Connections work when | Contacts an external site |
|---|---|---|
| Block selected countries | the country is not on your list | yes |
| Allow selected countries only | the country is on your list | yes |
| VPN only | the route to the internet goes through a VPN | no |
| Trusted networks only | the current network is on your list | no |
| Selected addresses only | your external address is on your list | yes |
| Local only | never; only models on this computer answer | no |
| Own rules | every condition you turned on is met | only if a condition needs it |

An empty list never opens access: with no allowed countries, trusted networks or allowed addresses, connections stay blocked. An empty list of *blocked* countries means there is nothing to block, and the status says **Limited protection**.

## Profiles

| Profile | Behaviour |
|---|---|
| Standard | Your conditions, one check after a change, automatic return |
| Strict | Any system network event blocks connections; two checks from different sites; asks before returning |
| VPN only, Trusted networks, Local only | The mode of the same name with strict behaviour on failure |
| Custom | Whatever you set by hand |

You can save, rename, duplicate, delete, export and import your own profiles. An exported profile contains behaviour and countries. It never contains networks, addresses, connections, accounts or keys. An imported profile is only added to the list; it does not switch itself on.

## When the network breaks a rule

New requests are refused, retries and background calls stop, and sign-in is not refreshed. This always happens, because all of them use the same gateway. You choose the rest: cancel active requests, answer with a local model, mute the microphone, show a notification, play a sound.

**Warn only** keeps connections open on a known violation. The network is still verified first.
