# Changelog

## 0.1.3 - 2026-12-30

Senders with fixed ids refuse other ids at once, as BCP-007-03 asks.
Nothing changes for an application that does not call the new function.

- New `NodeImplementation::fixed_sender_ids()`, for applications whose Senders write one
  given flow in one given domain (`Sender::mxl_flow_id`, `Sender::mxl_domain_id`).
  - `/constraints` lists exactly these ids. A PATCH or bulk entry with another id is
    refused with 400, also when it is only staged or scheduled, and `/staged` stays as it
    was (BCP-007-03). Without it, the crate stages such an id and the application can only
    refuse the activation (500).
  - `null` and `"auto"` stand for the Sender's own ids; `/active` shows these.
  - When the application inserts the Sender again with new ids, `/staged`, `/active` and a
    pending scheduled activation follow. `restore()` gives a saved Sender its ids of today
    and keeps `master_enable`, so a Sender that was off stays off.

## 0.1.2 - 2026-12-28

Bug fixes for activations and shutdown, and a new call for `/readyz`. No settings change.

- New `Node::was_registered()`: true once a registry has taken the node. It stays true when
  the registry is lost later and does not wait for the Query API. Use it for the status code
  of `/readyz`, so that `/readyz` stays 200 when the registry is lost later, and show
  `is_registered()` (unchanged, the current state) in the body and in a metric.
- A panic in the activation callback counts as a refusal (500). Before, it closed the
  connection, stopped the rest of a bulk request, and after a scheduled activation the port
  answered 423 until the schedule was cancelled. A panic in `on_connections_changed` is
  logged and does not fail the activation.
- `Server::run` ends at most one second (or `activation_timeout`, if longer) after
  `shutdown`. Before, a client with an unfinished request held it open for ever.
- `Node::set_active` raises the IS-04 `version` also when only the MXL domain or flow id
  changed. Before, a controller that follows the registry did not notice the new flow.
- A client that closes the connection during a PATCH no longer stops the activation half
  way. The application could already use the new flow while `/active` showed the old one.
- A relative activation with a very large `requested_time` stays pending. Before, it ran at
  once (overflow).
- New `docs/contract-conformance.md`: what the crate does for a media function, and what the
  function has to do itself. The README describes `HTTP_PROXY` / `NO_PROXY` and the format
  change of an output.

## 0.1.1 - 2026-10-11

- `NMOS_REGISTRY_ADDRESS` and `NMOS_QUERY_ADDRESS` accept a DNS name (for example a
  Kubernetes Service name) as well as an IPv4 literal. `NMOS_HOST_ADDRESS` stays an
  IPv4 literal.
- Scheduled activations call the handler at their time, not up to about 1 ms
  later: the activation is prepared 2 ms early and the last wait blocks on the
  system clock (`Clock::block_until`) instead of tokio's 1 ms timer. A reader of
  `/active` right after the time saw the old state (AMWA IS-05-01 test_28 warned
  "later than expected" in about 15 % of the runs against the mixer).

## 0.1.0 - 2026-10-11

First release: the NMOS node of `LeeO86/strom` 1.0.1 as a standalone crate.

- IS-04 v1.3 Node API, IS-05 v1.2 Connection API, BCP-007-03 MXL transport.
- One resource per call (`insert_device`, `insert_source`, `insert_flow`,
  `insert_sender`, `insert_receiver`, `erase`), as the siblings' nmos-cpp nodes.
- Activation callback per resource with a timeout; accept/reject; `active`,
  `subscription` and `version` change only on accept.
- Scheduled activations (absolute, relative) on `CLOCK_TAI`, with 423 locking and
  cancellation; per-entry bulk results.
- Registration in order, heartbeats, re-registration after a 404 or a stale 200,
  backoff, Query API readiness, deregistration of every resource with the Node last.
- `Settings::apply_env` for the platform names; DNS-SD behind the `dns-sd` feature,
  off by default.
- Persistence hook (`connections`, `on_connections_changed`, `restore`).

Changes against Strom 1.0.1's built-in node:

- `version` and `activation_time` are TAI (`CLOCK_TAI`), not UTC; versions strictly
  increase and change on every activation.
- Scheduled activations work (they answered 400 before).
- A heartbeat 404 re-registers; deregistration uses the plural IS-04 paths
  (`/resource/nodes/{id}`) and deletes every resource.
- The Node `href` is the API base URL; Devices list the Connection API in `controls`;
  audio Sources carry `channels`; bulk errors carry `error` and `debug`.
- DNS-SD browses `_nmos-register._tcp` (v1.3) as well and advertises the node only in
  peer-to-peer mode, with `api_auth`.
