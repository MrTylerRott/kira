# Developer integration guide

The guard is a separate crate, `rust/crates/guard` (`kira-guard`). It does not depend on Kira, has no user interface and contains no service names or user-facing explanations. Decisions come out as codes.

```rust
use kira_guard::{center::Guard, policy::Mode, registry::{self, Link}};

registry::set(vec![Link {
    id: registry::id("my-api"),
    name: "My API".into(),
    host: "api.example.com".into(),
    ..Default::default()
}]);

let guard = Guard::open(&data_dir);          // starts the gateway
guard.start();                               // starts watching the network
guard.edit(|s| {
    s.rules.on = true;
    s.rules.mode = Mode::Vpn;
})?;

let proxy = kira_guard::way("my-api").unwrap(); // for any HTTP client
kira_guard::dress(&mut command, "my-api");      // for a child process
if let Err(verdict) = kira_guard::permit("my-api") { /* verdict.status says why */ }
```

Open the guard before anything that may use the network.

## Modules

| Module | Content |
|---|---|
| `registry` | Connections: identity, place, control |
| `policy` | Rules and decisions; no network, clock or I/O |
| `state` | Network state, epochs, approvals |
| `watch`, `road` | System events; interface, gateway, DNS, VPN |
| `probe`, `geo` | External address; country database |
| `tunnel`, `upstream` | Gateway; the user's proxies |
| `center` | Settings, event loop, news |
| `profile`, `sim` | Profiles; simulations |
| `journal`, `meter`, `keep` | Log, counters, files |

## Callbacks

- `Guard::on_cut`: cancel your running requests whose connection is no longer allowed. Return their identifiers.
- `Guard::on_news`: something worth telling the user: topic, connections, verdict.
- `Guard::on_change`: refresh your interface.
- `Guard::sync(links)`: call when connections are added, removed or changed. Nothing happens if the list is the same.

## Things to keep in mind

- `permit` is a courtesy that explains a refusal. The gateway is what enforces it. A client that does not use `way` is not protected.
- One guard per process.
- Call `State::set_local(true)` if you have a local fallback, so verdicts say when to use it.

## Tests

```
cargo test -p kira-guard                    # rules, state, gateway, full cycle, simulations
cargo test -p kira-guard --test real_net -- --ignored --nocapture   # changes one system route; run in a container or a CI machine
```
