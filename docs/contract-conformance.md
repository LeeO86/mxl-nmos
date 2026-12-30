# Conformance with the media function contract

`mxl-nmos` is a library, not a media function. The contract is a list of requirements for
containerised MXL media functions, kept by the maintainer and not published yet. This
table covers its section 5 (NMOS) and the few other requirements that touch the crate: what the crate
does by itself, and what the function that uses it has to do. A function lists the
result in its own table.

Status: **met** = the crate does it; **function** = the crate offers what is needed, the
function has to use it; **gap** = not possible with the crate today.

| Id | Status | What the crate does, evidence | What the function has to do |
| --- | --- | --- | --- |
| NMOS-1 | met | IS-04 v1.3, IS-05 v1.2; AMWA IS-04-01, IS-05-01, IS-05-02 in CI | |
| NMOS-2 | met | AMWA BCP-007-03-01 in CI | |
| NMOS-3 | function | Node id from `NMOS_SEED`, all others from the node id and the key (UUIDv5): `src/ids.rs`, `tests/is04.rs` | Set `NMOS_SEED` (without it the ids are random, or kept in `id_path`). Give every Sender an `mxl_flow_id`, for example from `ids::derive_id`; without one the crate picks a random id. Derive the output domain id the same way |
| NMOS-4 | function | The id depends on the `key` only, not on order or label | Use a stable key per port, never a list position |
| NMOS-5 | met | `ids::tests::seed_ids_are_stable` | |
| NMOS-6 | met | `settings::tests::platform_names_are_applied` | |
| NMOS-7 | met | On the Node and every Device: `node_api_lists_and_resources` | Call `apply_env`, or fill `Settings::tags` |
| NMOS-8 | function | `add_group_hint` | Set the group hints |
| NMOS-9, 10, 12 | function | | Labels and number of ports are the function's |
| NMOS-11 | function | An insert with a new label is sent to the registry at once: `runtime_changes_reach_the_registry_and_shutdown_deletes_in_reverse_order` | Insert the resource again after a change; warn in the UI |
| NMOS-13 | met | `platform_names_are_applied`, `query_overrides` | |
| NMOS-14 | met | Off by default. Without the cargo feature `dns-sd` there is no mDNS code at all; with it, `Discovery::start` ends at once when the setting is off. No Avahi or D-Bus | With the feature off, `NMOS_DNS_SD=true` finds no registry and the node never registers: refuse it, or build with the feature |
| NMOS-15 | met | Retries for ever (1 to 10 s apart), registers again after a 404: `tests/registration.rs`, `ci/registry-it.sh` | Do not make media wait for the node |
| NMOS-16 | met | `href`, `api.endpoints` and the Device control use `NMOS_HOST_ADDRESS`, else the first IPv4 address that is neither loopback nor link-local: `tests/is04.rs` | Addresses outside the node (previews, SDP) are the function's |
| NMOS-17 | met | A name, `0.0.0.0` or loopback in `NMOS_HOST_ADDRESS` is an error; with a registry, `Node::new` fails when no other address exists. The Node's informative `hostname` field holds the system's host name, as with nmos-cpp; it is not an address | |
| NMOS-18 | not applicable | | |
| NMOS-19 | function | `auto` resolves to the Sender's current `mxl_flow_id`: `is04_and_is05_agree_after_a_format_change` | After a format change, the order in the README ("Format change of an output"). With `fixed_sender_ids()`, inserting the Sender again is enough: `a_scheduled_off_survives_a_format_change` |
| NMOS-20 | met | `sr-ctrl/v1.2` on every Device; AMWA IS-05-01 | |
| NMOS-21 | function | Every activation calls the callback, also with unchanged parameters: `a_receiver_without_sender_id_is_active_on_is04_too` | Close and open the flow in the callback, for this port only |
| NMOS-22 | met | `subscription` is built from the active state, for Senders and Receivers. A Receiver that is enabled without a `sender_id` is active with `sender_id` null | Report changes that do not come from IS-05 with `set_active`. A PATCH that leaves out `sender_id` keeps the one before (IS-05); a controller should always send it |
| NMOS-23 | gap | A flow that does not exist yet is passed on and can be accepted. A domain that is not in the function's domain list is refused with 400 and the reason | |
| NMOS-24 | function | `on_connections_changed`, `connections`, `restore`. With `fixed_sender_ids()` a saved Sender gets its ids of today and keeps `master_enable`: `a_restore_keeps_master_enable_and_takes_the_ids_of_today` | Save and restore. A connection that the callback refuses at the restore is no longer in `connections()` |
| NMOS-25 | met | The crate sends nothing to other nodes | |
| NMOS-26 | function | On a refusal or a timeout the answer is 500 and `/active` stays: `a_rejected_activation_leaves_active_unchanged`. A client that goes away does not stop the activation: `tests/http.rs`. With `fixed_sender_ids()` a foreign id on a Sender is refused with 400 when it is staged, and `/constraints` lists the own ids: `tests/fixed_sender_ids.rs` | Refuse what is not done, also `master_enable: false`. Call `fixed_sender_ids()` when a controller cannot choose the ids; without it, refuse a foreign id on a Sender in the callback. Apply nothing after `activation_timeout`. Do not panic in `on_connections_changed`: it is only logged, and the connection is not saved |
| NMOS-27 | function | An activation ends after `activation_timeout` (2 s) | Do not wait for media in the callback; start the server early |
| CFG-8 | function | Requests to the registry follow `HTTP_PROXY` and `NO_PROXY` | Document it |
| HLT-2 | function | `was_registered()`, `is_registered()`: `tests/registration.rs` | Use the first for the status code, the second in the body and a metric |
| HLT-4 | gap | The listener has no time-out for clients that send nothing and no limit on open connections. More of them than the process may open files stop every listener in the process until they close | Set a high limit of open files, keep the port on a protected network |
| SHD-1, SHD-4 | function | `shutdown(timeout)` deletes every resource, the Node last, within the timeout; an unreachable registry does not delay it longer | Call it after media has stopped, with less than `SHUTDOWN_TIMEOUT_S` |
