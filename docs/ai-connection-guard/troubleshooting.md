# Troubleshooting

**Connections stay blocked after the network returned.** Look at the overview. "Waiting for your approval" means the profile asks before returning: press **Resume**. "Network not verified" means the check sites did not answer; Kira retries after 2, 4 and 8 seconds, then every minute.

**"Your rules need the country, but the external check is off".** Turn on **Ask a site for the external address** in **Privacy**, or use a mode that does not need it: VPN only or Trusted networks.

**VPN is on, but Kira says traffic bypasses it.** The default route does not use the VPN interface. This happens with split tunnelling and with VPNs that only change the browser's proxy settings.

**A connection is closed although the network is fine.** With split tunnelling, traffic to one server may take a route that was not verified. Kira closes such connections.

**The home network is not recognised.** The router was replaced, or its hardware address is not known yet. Reconnect, wait a few seconds and press **Trust the current network** again.

**The status is "Limited protection".** The reason is written under it. The usual ones: no conditions selected, Fail Open is on, active requests are not cancelled, or one connection has partial control.

**"The protection settings file could not be read".** Kira cannot know which rules were in it or whether the emergency stop was on, so it blocks cloud connections. The old file is kept next to the new one with the extension `.bad`. Set the rules again and press **Restore connections**.

**The shortcut is not accepted.** Another program uses it, or it has no modifier key.

**Reporting a problem.** In **Network**, press **Copy diagnostic details**. The text contains versions, modes and counts, without addresses, network names or accounts.
