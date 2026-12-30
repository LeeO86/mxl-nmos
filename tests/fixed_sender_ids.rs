//! Senders with fixed MXL ids (`NodeImplementation::fixed_sender_ids`): what a Sender
//! cannot apply is refused when it is staged (BCP-007-03).

mod common;

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::http::StatusCode;
use common::*;
use mxl_nmos::clock::TaiTime;
use mxl_nmos::{
    ActiveConnection, Cause, MxlDomain, Node, NodeImplementation, Role, SavedConnection, Sender,
};
use serde_json::{json, Value};
use uuid::Uuid;

/// Visible for this node, but not the Sender's.
const OTHER_DOMAIN: Uuid = Uuid::from_u128(0x3310f209_9351_47c0_b9a2_14c59b6a4c24);
const OTHER_FLOW: Uuid = Uuid::from_u128(0x5b5e1c1a_1111_4111_8111_222222222222);

fn both_domains() -> Vec<MxlDomain> {
    let mut all = domains();
    all.push(MxlDomain {
        id: OTHER_DOMAIN,
        label: "Blue".into(),
        path: "/Volumes/mxl/blue".into(),
    });
    all
}

fn fixed() -> Harness {
    harness_configured(
        settings(),
        TestClock::new(TaiTime::new(1_800_000_000, 0)),
        |i| i.fixed_sender_ids().domains(both_domains),
    )
}

async fn leaf(h: &Harness, kind: &str, id: Uuid, leaf: &str) -> Value {
    h.get(&format!(
        "/x-nmos/connection/v1.2/single/{kind}/{id}/{leaf}"
    ))
    .await
}

/// The Sender again with another flow id, as after a format change.
fn change_flow(node: &Node, flow: Uuid) {
    let mut sender = Sender::mxl("video-out", "video-out", "dev");
    sender.mxl_domain_id = Some(DOMAIN);
    sender.mxl_flow_id = Some(flow);
    node.insert_sender(sender).unwrap();
}

fn connection(master_enable: bool, flow: Uuid) -> ActiveConnection {
    ActiveConnection {
        master_enable,
        peer_id: None,
        mxl_domain_id: Some(DOMAIN),
        mxl_flow_id: Some(flow),
    }
}

/// PATCH bodies with an id that is not the Sender's, in every kind of request.
fn foreign_patches() -> Vec<Value> {
    let mut patches = Vec::new();
    for leg in [
        json!({"mxl_flow_id": OTHER_FLOW}),
        json!({"mxl_domain_id": OTHER_DOMAIN}),
        json!({"mxl_domain_id": DOMAIN, "mxl_flow_id": OTHER_FLOW}),
        json!({"mxl_domain_id": OTHER_DOMAIN, "mxl_flow_id": "auto"}),
    ] {
        for activation in [
            json!(null),
            json!({"mode": "activate_immediate"}),
            json!({"mode": "activate_scheduled_relative", "requested_time": "5:0"}),
            json!({"mode": "activate_scheduled_absolute", "requested_time": "1800000005:0"}),
        ] {
            let mut patch = json!({"master_enable": false, "transport_params": [leg]});
            if !activation.is_null() {
                patch["activation"] = activation;
            }
            patches.push(patch);
        }
    }
    patches
}

#[tokio::test]
async fn constraints_list_only_the_own_ids() {
    let h = fixed();
    assert_eq!(
        leaf(&h, "senders", h.sender_id(), "constraints").await,
        json!([{"mxl_domain_id": {"enum": [DOMAIN]}, "mxl_flow_id": {"enum": [VIDEO_FLOW]}}])
    );
    let visible = json!([{"mxl_domain_id": {"enum": [DOMAIN, OTHER_DOMAIN]}, "mxl_flow_id": {}}]);
    assert_eq!(
        leaf(&h, "receivers", h.receiver_id(), "constraints").await,
        visible
    );
}

#[tokio::test(start_paused = true)]
async fn a_foreign_id_is_refused_at_staging_and_changes_nothing() {
    let h = fixed();
    let id = h.sender_id();
    let staged = leaf(&h, "senders", id, "staged").await;
    let active = leaf(&h, "senders", id, "active").await;
    for patch in foreign_patches() {
        let (status, body) = h.patch("senders", id, patch.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{patch}: {body}");
        let reason = body["debug"].as_str().unwrap();
        assert!(reason.contains("not in /constraints"), "{reason}");
        assert_eq!(leaf(&h, "senders", id, "staged").await, staged, "{patch}");

        // An empty part of the path does not pass the check.
        let uri = format!("/x-nmos/connection/v1.2//single/senders/{id}/staged");
        let (status, _, _) = h.call("PATCH", &uri, Some(patch)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(leaf(&h, "senders", id, "active").await, active);
    assert!(h.activations().is_empty());
}

#[tokio::test]
async fn a_refused_cancel_leaves_the_schedule() {
    let h = fixed();
    let id = h.sender_id();
    let later = json!({"mode": "activate_scheduled_relative", "requested_time": "60:0"});
    let (status, _) = h.patch("senders", id, json!({"activation": later})).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _) = h
        .patch(
            "senders",
            id,
            json!({"activation": {"mode": null}, "transport_params": [{"mxl_flow_id": OTHER_FLOW}]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let staged = leaf(&h, "senders", id, "staged").await;
    assert_eq!(staged["activation"]["mode"], "activate_scheduled_relative");
}

#[tokio::test]
async fn bulk_refuses_only_the_entry_with_a_foreign_id() {
    let h = fixed();
    let id = h.sender_id();
    let mut entries: Vec<Value> = foreign_patches()
        .into_iter()
        .map(|params| json!({"id": id, "params": params}))
        .collect();
    let refused = entries.len();
    entries.push(json!({"id": id, "params": {
        "master_enable": false,
        "activation": {"mode": "activate_immediate"},
        "transport_params": [{"mxl_flow_id": VIDEO_FLOW}]
    }}));
    let (status, _, body) = h
        .call(
            "POST",
            "/x-nmos/connection/v1.2/bulk/senders",
            Some(json!(entries)),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    for entry in &body.as_array().unwrap()[..refused] {
        assert_eq!(entry["code"], 400, "{entry}");
        assert!(entry["debug"].as_str().unwrap().contains("/constraints"));
    }
    assert_eq!(body[refused]["code"], 200, "{body}");
    assert_eq!(h.activations().len(), 1);
}

#[tokio::test]
async fn null_auto_and_the_own_ids_are_accepted() {
    // The application's `auto` rule is not asked for a fixed id.
    let h = harness_configured(
        settings(),
        TestClock::new(TaiTime::new(1_800_000_000, 0)),
        |i| {
            i.fixed_sender_ids()
                .on_resolve_auto(|_| Ok((Some(OTHER_DOMAIN), Some(OTHER_FLOW))))
        },
    );
    let id = h.sender_id();
    let upper = |id: Uuid| json!(id.to_string().to_uppercase());
    for (domain, flow, master_enable) in [
        (json!(null), json!(null), false),
        (json!("auto"), json!("auto"), true),
        (json!(DOMAIN), json!(VIDEO_FLOW), false),
        (upper(DOMAIN), upper(VIDEO_FLOW), true),
    ] {
        let (status, body) = h
            .patch(
                "senders",
                id,
                json!({"master_enable": master_enable, "activation": {"mode": "activate_immediate"},
                       "transport_params": [{"mxl_domain_id": domain, "mxl_flow_id": flow}]}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let expected = connection(master_enable, VIDEO_FLOW);
        assert_eq!(h.node.active(Role::Sender, "video-out"), Some(expected));
        let call = h.activations().pop().unwrap();
        assert_eq!(call.mxl_flow_id, Some(VIDEO_FLOW));
        assert_eq!(call.master_enable, master_enable);
    }
}

#[tokio::test(start_paused = true)]
async fn a_scheduled_off_survives_a_format_change() {
    let h = fixed();
    let id = h.sender_id();
    let (status, _) = h
        .patch(
            "senders",
            id,
            json!({"master_enable": false,
                   "activation": {"mode": "activate_scheduled_relative", "requested_time": "5:0"}}),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let before = h.version_of("senders", id).await;
    change_flow(&h.node, OTHER_FLOW);
    assert!(h.version_of("senders", id).await > before);
    for name in ["staged", "active"] {
        let doc = leaf(&h, "senders", id, name).await;
        assert_eq!(doc["transport_params"][0]["mxl_flow_id"], json!(OTHER_FLOW));
    }
    assert_eq!(
        h.node.active(Role::Sender, "video-out"),
        Some(connection(true, OTHER_FLOW))
    );

    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(
        h.node.active(Role::Sender, "video-out"),
        Some(connection(false, OTHER_FLOW))
    );
    let call = h.activations().pop().unwrap();
    assert_eq!(call.cause, Cause::Scheduled);
    assert_eq!(call.mxl_flow_id, Some(OTHER_FLOW));
    let (status, _) = h
        .patch(
            "senders",
            id,
            json!({"transport_params": [{"mxl_flow_id": VIDEO_FLOW}]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "the old id is foreign now");
}

#[tokio::test]
async fn a_format_change_during_an_activation_shows_the_new_id() {
    let slot: Arc<OnceLock<Node>> = Arc::default();
    let in_callback = slot.clone();
    let implementation = NodeImplementation::new(move |_| {
        let slot = in_callback.clone();
        Box::pin(async move {
            change_flow(slot.get().unwrap(), OTHER_FLOW);
            Ok(())
        })
    })
    .fixed_sender_ids();
    let node = Node::new(settings(), implementation).unwrap();
    build(&node);
    let _ = slot.set(node.clone());
    let id = node.resource_id(mxl_nmos::ResourceType::Sender, "video-out");
    let (status, _, _) = call(
        &node.router(),
        "PATCH",
        &format!("/x-nmos/connection/v1.2/single/senders/{id}/staged"),
        Some(json!({"master_enable": false, "activation": {"mode": "activate_immediate"}})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        node.active(Role::Sender, "video-out"),
        Some(connection(false, OTHER_FLOW))
    );
}

#[tokio::test]
async fn a_restore_keeps_master_enable_and_takes_the_ids_of_today() {
    let h = fixed();
    let saved = SavedConnection {
        role: Role::Sender,
        key: "video-out".into(),
        active: ActiveConnection {
            mxl_domain_id: Some(OTHER_DOMAIN),
            ..connection(false, OTHER_FLOW)
        },
    };
    assert!(h.node.restore(vec![saved]).await.is_empty());
    let call = h.activations().pop().unwrap();
    assert_eq!(call.cause, Cause::Restore);
    assert!(!call.master_enable);
    assert_eq!(
        (call.mxl_domain_id, call.mxl_flow_id),
        (Some(DOMAIN), Some(VIDEO_FLOW))
    );
    let today = connection(false, VIDEO_FLOW);
    assert_eq!(h.node.active(Role::Sender, "video-out"), Some(today));
    let staged = leaf(&h, "senders", h.sender_id(), "staged").await;
    assert_eq!(staged["master_enable"], false);
    assert_eq!(
        staged["transport_params"][0]["mxl_flow_id"],
        json!(VIDEO_FLOW)
    );
}

#[tokio::test]
async fn an_id_the_sender_does_not_name_is_not_fixed() {
    let h = fixed();
    let mut sender = Sender::mxl("video-out", "video-out", "dev");
    sender.mxl_domain_id = Some(DOMAIN);
    h.node.insert_sender(sender).unwrap();
    assert_eq!(
        leaf(&h, "senders", h.sender_id(), "constraints").await,
        json!([{"mxl_domain_id": {"enum": [DOMAIN]}, "mxl_flow_id": {}}])
    );
    let patch = json!({"transport_params": [{"mxl_flow_id": OTHER_FLOW}]});
    let (status, _) = h.patch("senders", h.sender_id(), patch).await;
    assert_eq!(status, StatusCode::OK);
}

/// Without `fixed_sender_ids` everything is as in 0.1.2.
#[tokio::test]
async fn by_default_a_controller_chooses_the_ids() {
    let h = harness();
    let id = h.sender_id();
    assert_eq!(
        leaf(&h, "senders", id, "constraints").await,
        json!([{"mxl_domain_id": {"enum": [DOMAIN]}, "mxl_flow_id": {}}])
    );
    let patch = json!({"activation": {"mode": "activate_immediate"},
                       "transport_params": [{"mxl_domain_id": null, "mxl_flow_id": OTHER_FLOW}]});
    let (status, _) = h.patch("senders", id, patch).await;
    assert_eq!(status, StatusCode::OK);
    let active = h.node.active(Role::Sender, "video-out").unwrap();
    assert_eq!(
        (active.mxl_domain_id, active.mxl_flow_id),
        (None, Some(OTHER_FLOW))
    );
    change_flow(&h.node, VIDEO_FLOW);
    assert_eq!(h.node.active(Role::Sender, "video-out"), Some(active));
}
