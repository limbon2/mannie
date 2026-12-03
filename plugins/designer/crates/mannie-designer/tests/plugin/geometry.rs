use mannie_plugin_harness::host::HostedPlugin;
use mannie_plugin_sdk::services::graphics::{GraphicsColor, GraphicsRectangle, GraphicsScene};
use serde_json::{Value, json};

use super::{
    RecordingGraphics, drawn_scene, mannie_plugin, open_viewport, rectangle, selection_overlays,
};
use crate::graphics::Call;

async fn select_rectangle(
    hosted: &HostedPlugin,
    graphics: &RecordingGraphics,
    project_id: &str,
) -> (Value, Value, GraphicsScene) {
    let target = json!({"projectId": project_id, "lease": "lease-1"});
    let document = hosted
        .invoke("read_viewport_document", target.clone())
        .await
        .expect("the open viewport has a seeded rectangle");
    graphics.calls();

    let id = &document["elements"][0]["id"];
    let selection = json!({"projectId": project_id, "lease": "lease-1", "elementIds": [id]});
    hosted
        .invoke("set_viewport_selection", selection)
        .await
        .expect("the current lease can select its rectangle");

    let edit = json!({
        "projectId": project_id, "lease": "lease-1", "elementId": id, "revision": document["revision"],
        "x": -12.25, "y": 23.5, "width": 76.75, "height": 1.0
    });
    (target, edit, drawn_scene(graphics))
}

#[tokio::test]
async fn geometry_previews_the_fill_and_outline_and_commits_once() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let (target, mut edit, initial) = select_rectangle(&hosted, &graphics, &scope.project).await;
    hosted
        .invoke("set_viewport_geometry", edit.clone())
        .await
        .unwrap();

    let preview = drawn_scene(&graphics);
    let expected = GraphicsRectangle::new(-12.25, 23.5, 76.75, 1.0, GraphicsColor::new(255, 0, 0));
    assert_eq!(*rectangle(&preview), expected);
    assert_eq!(preview.overlays, selection_overlays(expected));

    let read = hosted
        .invoke("read_viewport_document", target.clone())
        .await
        .unwrap();
    assert_eq!(read["revision"], 1);
    assert_eq!(read["elements"][0]["x"], 64.0);
    let calls = graphics.calls();
    let [Call::Draw(_, _, restored), Call::Place(_, _, _)] = calls.as_slice() else {
        panic!("expected the confirmed scene after reading: {calls:?}");
    };
    assert_eq!(*restored, initial);

    graphics.fail_next_draw();

    let refusal = hosted
        .invoke("commit_viewport_geometry", edit.clone())
        .await
        .unwrap_err();
    assert_eq!(refusal.code(), "designer.render_failed");

    let saved = hosted
        .invoke("commit_viewport_geometry", edit.clone())
        .await
        .unwrap();
    assert_eq!(drawn_scene(&graphics), preview);
    assert_eq!(saved["revision"], 2);
    assert_eq!(saved["elements"][0]["id"], edit["elementId"]);
    for field in ["x", "y", "width", "height"] {
        assert_eq!(saved["elements"][0][field], edit[field]);
    }

    edit["revision"] = saved["revision"].clone();

    let unchanged = hosted
        .invoke("commit_viewport_geometry", edit)
        .await
        .unwrap();
    assert_eq!(unchanged, saved);
    assert_eq!(
        hosted
            .invoke("read_viewport_document", target)
            .await
            .unwrap(),
        saved
    );
}

#[tokio::test]
async fn hiding_the_surface_discards_geometry_but_keeps_the_confirmed_selection() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let (target, edit, initial) = select_rectangle(&hosted, &graphics, &scope.project).await;
    hosted.invoke("set_viewport_geometry", edit).await.unwrap();
    assert_ne!(drawn_scene(&graphics), initial);

    let crop = json!({"x": 0, "y": 0, "width": 640, "height": 400});
    let mut hide = target.clone();
    hide["placement"] = json!({"bounds": crop, "clip": crop, "visible": false, "scaleFactor": 1});
    hosted.invoke("place_viewport", hide).await.unwrap();

    let calls = graphics.calls();
    let [Call::Place(_, _, placement), Call::Draw(_, _, restored)] = calls.as_slice() else {
        panic!("expected the hidden surface to discard its preview: {calls:?}");
    };
    assert!(!placement.visible);
    assert_eq!(*restored, initial);

    let read = hosted
        .invoke("read_viewport_document", target)
        .await
        .unwrap();
    assert_eq!(read["revision"], 1);
}

#[tokio::test]
async fn invalid_geometry_and_stale_targets_cannot_save_or_preview() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let (target, edit, initial) = select_rectangle(&hosted, &graphics, &scope.project).await;

    for command in ["set_viewport_geometry", "commit_viewport_geometry"] {
        for (field, value, code) in [
            ("width", json!(0.999), "invalid_input"),
            ("height", json!(0), "invalid_input"),
            ("y", json!(32767.25), "invalid_input"),
            ("x", json!(-32768.25), "invalid_input"),
            ("elementId", json!("unknown"), "invalid_input"),
            ("lease", json!("old"), "designer.stale_lease"),
            (
                "projectId",
                json!("0199e0f2-0000-7000-8000-000000000001"),
                "designer.stale_lease",
            ),
        ] {
            let mut wrong = edit.clone();
            wrong[field] = value;

            let refusal = hosted.invoke(command, wrong).await.unwrap_err();
            assert_eq!(refusal.code(), code);
        }
        assert_eq!(graphics.calls(), Vec::new());

        for (field, value) in [
            ("revision", json!(0)),
            ("elementId", json!("0199e0f2-0000-7000-8000-000000000001")),
        ] {
            hosted
                .invoke("set_viewport_geometry", edit.clone())
                .await
                .unwrap();
            assert_ne!(drawn_scene(&graphics), initial);

            let mut stale = edit.clone();
            stale[field] = value;

            let refusal = hosted.invoke(command, stale).await.unwrap_err();
            assert_eq!(refusal.code(), "designer.stale_revision");
            assert_eq!(drawn_scene(&graphics), initial);

            let read = hosted
                .invoke("read_viewport_document", target.clone())
                .await
                .unwrap();
            assert_eq!(read["revision"], 1);
            graphics.calls();
        }
    }
}

#[tokio::test]
async fn a_failed_geometry_write_restores_the_confirmed_pixels_and_revision() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let (target, edit, initial) = select_rectangle(&hosted, &graphics, &scope.project).await;
    hosted
        .invoke("set_viewport_geometry", edit.clone())
        .await
        .unwrap();

    let draft = drawn_scene(&graphics);

    hosted
        .core
        .store
        .execute_unlisted(
            "CREATE TRIGGER refuse_geometry BEFORE UPDATE OF width ON designer_elements
         BEGIN SELECT RAISE(ABORT, 'refuse the test geometry'); END",
        )
        .await
        .unwrap();

    let error = hosted
        .invoke("commit_viewport_geometry", edit.clone())
        .await
        .unwrap_err();
    assert_eq!(error.code(), "designer.storage_failed");
    let calls = graphics.calls();
    let [Call::Draw(_, _, candidate), Call::Draw(_, _, restored)] = calls.as_slice() else {
        panic!("expected candidate then rollback: {calls:?}");
    };
    assert_eq!(*candidate, draft);
    assert_eq!(*restored, initial);

    let confirmed = hosted
        .invoke("read_viewport_document", target)
        .await
        .unwrap();
    assert_eq!(confirmed["revision"], 1);
    assert_eq!(confirmed["elements"][0]["x"], 64.0);
    hosted
        .core
        .store
        .execute_unlisted("DROP TRIGGER refuse_geometry")
        .await
        .unwrap();

    let saved = hosted
        .invoke("commit_viewport_geometry", edit)
        .await
        .unwrap();
    assert_eq!(saved["revision"], 2);
}

#[tokio::test]
async fn moving_both_axes_commits_at_exact_document_bounds_and_refuses_overflow() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let (_target, mut edit, _) = select_rectangle(&hosted, &graphics, &scope.project).await;
    edit["width"] = json!(240.0);
    edit["height"] = json!(160.0);
    edit["x"] = json!(32_528.0);
    edit["y"] = json!(-32_768.0);

    let saved = hosted
        .invoke("commit_viewport_geometry", edit.clone())
        .await
        .unwrap();
    assert_eq!(saved["revision"], 2);
    assert_eq!(saved["elements"][0]["x"], 32_528.0);
    assert_eq!(saved["elements"][0]["y"], -32_768.0);

    edit["revision"] = saved["revision"].clone();
    edit["x"] = json!(32_529.0);

    let refusal = hosted
        .invoke("commit_viewport_geometry", edit)
        .await
        .unwrap_err();
    assert_eq!(refusal.code(), "invalid_input");
}

#[tokio::test]
async fn resizing_updates_corner_handles_and_refuses_invalid_dimensions_before_the_host() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let (_target, mut edit, _) = select_rectangle(&hosted, &graphics, &scope.project).await;

    // Corner resize down to exact minimum dimensions (1 x 1) keeps all four corner handles valid.
    edit["x"] = json!(303.0);
    edit["y"] = json!(223.0);
    edit["width"] = json!(1.0);
    edit["height"] = json!(1.0);

    let minimal = hosted
        .invoke("commit_viewport_geometry", edit.clone())
        .await
        .unwrap();
    assert_eq!(minimal["revision"], 2);
    let minimal_rect =
        GraphicsRectangle::new(303.0, 223.0, 1.0, 1.0, GraphicsColor::new(255, 0, 0));
    assert_eq!(
        drawn_scene(&graphics).overlays,
        selection_overlays(minimal_rect)
    );

    // Edge resize stretching to full document bounds leaves the other axis untouched.
    edit["revision"] = minimal["revision"].clone();
    edit["x"] = json!(-32_768.0);
    edit["width"] = json!(65_536.0);

    let full_width = hosted
        .invoke("commit_viewport_geometry", edit.clone())
        .await
        .unwrap();
    assert_eq!(full_width["revision"], 3);
    assert_eq!(full_width["elements"][0]["y"], 223.0);
    assert_eq!(full_width["elements"][0]["height"], 1.0);
    let full_width_rect = GraphicsRectangle::new(
        -32_768.0,
        223.0,
        65_536.0,
        1.0,
        GraphicsColor::new(255, 0, 0),
    );
    assert_eq!(
        drawn_scene(&graphics).overlays,
        selection_overlays(full_width_rect)
    );

    // Invalid corner or edge resizes are refused by the plugin before any draw reaches the host.
    edit["revision"] = full_width["revision"].clone();
    for (x, y, width, height) in [
        (64.0, 64.0, 0.5, 160.0),
        (64.0, 64.0, 240.0, 0.5),
        (64.0, 64.0, -10.0, 160.0),
        (64.0, 64.0, 240.0, -10.0),
        (-32_769.0, 64.0, 240.0, 160.0),
        (32_768.0, 64.0, 1.0, 160.0),
        (64.0, -32_769.0, 240.0, 160.0),
        (64.0, 32_768.0, 240.0, 1.0),
    ] {
        let mut invalid = edit.clone();
        invalid["x"] = json!(x);
        invalid["y"] = json!(y);
        invalid["width"] = json!(width);
        invalid["height"] = json!(height);

        for command in ["set_viewport_geometry", "commit_viewport_geometry"] {
            let refusal = hosted.invoke(command, invalid.clone()).await.unwrap_err();
            assert_eq!(refusal.code(), "invalid_input");
        }
    }
    assert_eq!(graphics.calls(), Vec::new());
}

#[tokio::test]
async fn rotation_previews_commits_once_and_refuses_out_of_range_angles_before_the_host() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let (target, edit, _initial) = select_rectangle(&hosted, &graphics, &scope.project).await;
    let mut rotate = json!({
        "projectId": scope.project,
        "lease": "lease-1",
        "elementId": edit["elementId"],
        "revision": edit["revision"],
        "rotation": 45.0
    });

    hosted
        .invoke("set_viewport_rotation", rotate.clone())
        .await
        .unwrap();
    let preview = drawn_scene(&graphics);
    let expected = GraphicsRectangle::new(64.0, 64.0, 240.0, 160.0, GraphicsColor::new(255, 0, 0))
        .with_rotation(45.0);
    assert_eq!(*rectangle(&preview), expected);
    assert_eq!(preview.overlays, selection_overlays(expected));

    let saved = hosted
        .invoke("commit_viewport_rotation", rotate.clone())
        .await
        .unwrap();
    assert_eq!(drawn_scene(&graphics), preview);
    assert_eq!(saved["revision"], 2);
    assert_eq!(saved["elements"][0]["rotation"], 45.0);

    // Committing the same rotation writes nothing and keeps the revision unchanged.
    rotate["revision"] = saved["revision"].clone();
    let unchanged = hosted
        .invoke("commit_viewport_rotation", rotate.clone())
        .await
        .unwrap();
    assert_eq!(unchanged, saved);
    graphics.calls();

    // Invalid angles are refused by the plugin before reaching the host.
    for invalid_angle in [-0.5, 360.0, 720.0] {
        let mut bad = rotate.clone();
        bad["rotation"] = json!(invalid_angle);

        for command in ["set_viewport_rotation", "commit_viewport_rotation"] {
            let refusal = hosted.invoke(command, bad.clone()).await.unwrap_err();
            assert_eq!(refusal.code(), "invalid_input");
        }
    }
    assert_eq!(graphics.calls(), Vec::new());

    // Reading back confirms persistence.
    let read = hosted
        .invoke("read_viewport_document", target)
        .await
        .unwrap();
    assert_eq!(read, saved);
}

#[tokio::test]
async fn viewport_view_updates_the_scene_transform_and_refuses_out_of_bounds_values() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let (_target, _edit, _initial) = select_rectangle(&hosted, &graphics, &scope.project).await;

    hosted
        .invoke(
            "set_viewport_view",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "originX": 32.0,
                "originY": -16.0,
                "zoom": 2.0
            }),
        )
        .await
        .unwrap();
    let scene = drawn_scene(&graphics);
    assert_eq!(
        scene.view,
        mannie_plugin_sdk::services::graphics::GraphicsTransform::new(32.0, -16.0, 2.0)
    );
    assert_eq!(scene.overlays.len(), 7);

    // Out-of-bounds origins and zoom levels are refused before reaching the host.
    for (origin_x, origin_y, zoom) in [
        (0.0, 0.0, 0.04),
        (0.0, 0.0, 64.5),
        (-32_769.0, 0.0, 1.0),
        (0.0, 32_769.0, 1.0),
    ] {
        let refusal = hosted
            .invoke(
                "set_viewport_view",
                json!({
                    "projectId": scope.project,
                    "lease": "lease-1",
                    "originX": origin_x,
                    "originY": origin_y,
                    "zoom": zoom
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(refusal.code(), "invalid_input");
    }
    assert_eq!(graphics.calls(), Vec::new());
}

#[tokio::test]
async fn creating_and_deleting_elements_preserves_stacking_order_and_validates_inputs() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let target = json!({"projectId": scope.project, "lease": "lease-1"});
    let initial = hosted
        .invoke("read_viewport_document", target.clone())
        .await
        .unwrap();
    graphics.calls();

    let created = hosted
        .invoke(
            "create_viewport_element",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "revision": initial["revision"],
                "elementId": null,
                "x": 88.0,
                "y": 88.0,
                "width": 240.0,
                "height": 160.0,
                "rotation": 0.0,
                "fill": "#00ff00",
                "stackingPosition": null
            }),
        )
        .await
        .unwrap();
    let new_id = created["elementId"].as_str().unwrap().to_owned();
    assert_ne!(new_id, initial["elements"][0]["id"].as_str().unwrap());
    assert_eq!(created["document"]["revision"], 2);
    assert_eq!(created["document"]["elements"].as_array().unwrap().len(), 2);

    let scene = drawn_scene(&graphics);
    assert_eq!(scene.shapes.len(), 2);

    // Deleting the newly created element restores the original single-element scene.
    let after_delete = hosted
        .invoke(
            "delete_viewport_elements",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "revision": 2,
                "elementIds": [new_id]
            }),
        )
        .await
        .unwrap();
    assert_eq!(after_delete["revision"], 3);
    assert_eq!(after_delete["elements"].as_array().unwrap().len(), 1);
    assert_eq!(drawn_scene(&graphics).shapes.len(), 1);

    // Invalid creation/deletion inputs are refused before reaching the host.
    let bad_create = hosted
        .invoke(
            "create_viewport_element",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "revision": 3,
                "elementId": null,
                "x": 0.0,
                "y": 0.0,
                "width": 0.5,
                "height": 100.0,
                "rotation": 0.0,
                "fill": "#ff0000",
                "stackingPosition": null
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(bad_create.code(), "invalid_input");

    let empty_delete = hosted
        .invoke(
            "delete_viewport_elements",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "revision": 3,
                "elementIds": []
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(empty_delete.code(), "invalid_input");
    assert_eq!(graphics.calls(), Vec::new());
}

#[tokio::test]
async fn draft_rectangle_previews_above_shapes_and_clears_cleanly() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    graphics.calls();

    // Draft rectangle previews above existing shapes and clears on null draft or invalid input.
    hosted
        .invoke(
            "set_viewport_draft_rectangle",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "draft": { "x": 200.0, "y": 150.0, "width": 120.0, "height": 80.0, "fill": "#ff0000" }
            }),
        )
        .await
        .unwrap();
    let draft_scene = drawn_scene(&graphics);
    assert_eq!(draft_scene.shapes.len(), 2);
    assert_eq!(draft_scene.overlays.len(), 1);

    hosted
        .invoke(
            "set_viewport_draft_rectangle",
            json!({ "projectId": scope.project, "lease": "lease-1", "draft": null }),
        )
        .await
        .unwrap();
    let cleared_scene = drawn_scene(&graphics);
    assert_eq!(cleared_scene.shapes.len(), 1);
    assert_eq!(cleared_scene.overlays, Vec::new());

    let bad_draft = hosted
        .invoke(
            "set_viewport_draft_rectangle",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "draft": { "x": 0.0, "y": 0.0, "width": 0.25, "height": 10.0, "fill": "#ff0000" }
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(bad_draft.code(), "invalid_input");
    assert_eq!(graphics.calls(), Vec::new());
}

#[tokio::test]
async fn reordering_elements_updates_paint_order_persists_and_rejects_invalid_orders() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;

    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let target = json!({"projectId": scope.project, "lease": "lease-1"});
    let initial = hosted
        .invoke("read_viewport_document", target.clone())
        .await
        .unwrap();
    let first_id = initial["elements"][0]["id"].as_str().unwrap().to_owned();

    let created = hosted
        .invoke(
            "create_viewport_element",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "revision": 1,
                "elementId": null,
                "x": 88.0,
                "y": 88.0,
                "width": 240.0,
                "height": 160.0,
                "rotation": 0.0,
                "fill": "#0000ff",
                "stackingPosition": null
            }),
        )
        .await
        .unwrap();
    let second_id = created["elementId"].as_str().unwrap().to_owned();
    graphics.calls();

    let reordered = hosted
        .invoke(
            "reorder_viewport_elements",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "revision": 2,
                "order": [second_id, first_id]
            }),
        )
        .await
        .unwrap();
    assert_eq!(reordered["revision"], 3);
    assert_eq!(reordered["elements"][0]["id"], second_id);
    assert_eq!(reordered["elements"][1]["id"], first_id);

    let scene = drawn_scene(&graphics);
    let [
        mannie_plugin_sdk::services::graphics::GraphicsShape::Rectangle(bottom),
        mannie_plugin_sdk::services::graphics::GraphicsShape::Rectangle(top),
    ] = scene.shapes.as_slice()
    else {
        panic!("expected two shapes in reordered paint order");
    };
    assert_eq!(bottom.color, GraphicsColor::new(0, 0, 255));
    assert_eq!(top.color, GraphicsColor::new(255, 0, 0));

    // Reading back confirms persisted stacking order.
    let read = hosted
        .invoke("read_viewport_document", target)
        .await
        .unwrap();
    assert_eq!(read, reordered);
    graphics.calls();

    // Missing or duplicate IDs are refused before persisting.
    let dup_error = hosted
        .invoke(
            "reorder_viewport_elements",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "revision": 3,
                "order": [first_id, first_id]
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(dup_error.code(), "invalid_input");

    let missing_error = hosted
        .invoke(
            "reorder_viewport_elements",
            json!({
                "projectId": scope.project,
                "lease": "lease-1",
                "revision": 3,
                "order": [first_id]
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(missing_error.code(), "designer.stale_revision");
}

#[tokio::test]
async fn multi_selection_draws_aggregate_box_and_batch_create_restores_exact_positions() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;
    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let target = json!({"projectId": scope.project, "lease": "lease-1"});
    let initial = hosted
        .invoke("read_viewport_document", target)
        .await
        .unwrap();
    let first_id = initial["elements"][0]["id"].as_str().unwrap().to_owned();
    let spec = |id: Option<&str>,
                x: f64,
                y: f64,
                width: f64,
                height: f64,
                fill: &str,
                pos: Option<u32>| {
        json!({
            "elementId": id, "x": x, "y": y, "width": width, "height": height,
            "rotation": 0.0, "fill": fill, "stackingPosition": pos
        })
    };

    let created = hosted
        .invoke(
            "create_viewport_elements",
            json!({
                "projectId": scope.project, "lease": "lease-1", "revision": 1,
                "elements": [
                    spec(None, 200.0, 100.0, 120.0, 80.0, "#00ff00", None),
                    spec(None, 360.0, 180.0, 100.0, 90.0, "#0000ff", None)
                ]
            }),
        )
        .await
        .unwrap();
    assert_eq!(created["document"]["revision"], 2);
    let second_id = created["elementIds"][0].as_str().unwrap().to_owned();
    let third_id = created["elementIds"][1].as_str().unwrap().to_owned();
    graphics.calls();

    // Multi-selecting first and third draws 2 member outlines + 1 aggregate box + stem + 4 corners + rotation handle = 9 overlays.
    hosted
        .invoke(
            "set_viewport_selection",
            json!({"projectId": scope.project, "lease": "lease-1", "elementIds": [first_id, third_id]}),
        )
        .await
        .unwrap();
    let scene = drawn_scene(&graphics);
    assert_eq!(scene.overlays.len(), 9);
    let mannie_plugin_sdk::services::graphics::GraphicsOverlay::RectangleOutline(aggregate) =
        scene.overlays[2]
    else {
        panic!("expected enclosing aggregate outline");
    };
    assert_eq!(
        [aggregate.x, aggregate.y, aggregate.width, aggregate.height],
        [64.0, 64.0, 396.0, 206.0]
    );

    let deleted = hosted
        .invoke(
            "delete_viewport_elements",
            json!({"projectId": scope.project, "lease": "lease-1", "revision": 2, "elementIds": [first_id, third_id]}),
        )
        .await
        .unwrap();
    assert_eq!(deleted["revision"], 3);
    assert_eq!(deleted["elements"][0]["id"], second_id);

    let restored = hosted
        .invoke(
            "create_viewport_elements",
            json!({
                "projectId": scope.project, "lease": "lease-1", "revision": 3,
                "elements": [
                    spec(Some(&first_id), 64.0, 64.0, 240.0, 160.0, "#ff0000", Some(0)),
                    spec(Some(&third_id), 360.0, 180.0, 100.0, 90.0, "#0000ff", Some(2))
                ]
            }),
        )
        .await
        .unwrap();
    assert_eq!(restored["document"]["revision"], 4);
    let restored_ids: Vec<&str> = restored["document"]["elements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|el| el["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        restored_ids,
        vec![first_id.as_str(), second_id.as_str(), third_id.as_str()]
    );
}

#[tokio::test]
async fn set_viewport_marquee_draws_clears_and_validates_without_changing_document() {
    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;
    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let target = json!({"projectId": scope.project, "lease": "lease-1"});
    let initial = hosted
        .invoke("read_viewport_document", target.clone())
        .await
        .unwrap();
    graphics.calls();

    // Invalid marquee dimensions are refused at validation before reaching the graphics host.
    let invalid = hosted
        .invoke(
            "set_viewport_marquee",
            json!({
                "projectId": scope.project, "lease": "lease-1",
                "marquee": { "x": 10.0, "y": 20.0, "width": 0.0, "height": 50.0 }
            }),
        )
        .await;
    invalid.unwrap_err();
    assert_eq!(graphics.calls(), Vec::new());

    hosted
        .invoke(
            "set_viewport_marquee",
            json!({
                "projectId": scope.project, "lease": "lease-1",
                "marquee": { "x": 12.0, "y": 18.0, "width": 220.0, "height": 140.0 }
            }),
        )
        .await
        .unwrap();
    let with_marquee = drawn_scene(&graphics);
    let Some(mannie_plugin_sdk::services::graphics::GraphicsOverlay::Marquee(rect)) =
        with_marquee.overlays.last()
    else {
        panic!("expected marquee overlay, got {:?}", with_marquee.overlays);
    };
    assert_eq!(
        [rect.x, rect.y, rect.width, rect.height],
        [12.0, 18.0, 220.0, 140.0]
    );

    // Clearing the marquee removes the overlay and leaves the document unchanged.
    hosted
        .invoke(
            "set_viewport_marquee",
            json!({ "projectId": scope.project, "lease": "lease-1", "marquee": null }),
        )
        .await
        .unwrap();
    let cleared = drawn_scene(&graphics);
    assert_eq!(cleared.overlays, Vec::new());

    let after = hosted
        .invoke("read_viewport_document", target)
        .await
        .unwrap();
    assert_eq!(after["revision"], initial["revision"]);
}

#[tokio::test]
async fn batch_transforms_preview_commit_atomically_and_refuse_invalid_bounds() {
    use mannie_plugin_sdk::services::graphics::GraphicsShape;

    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;
    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let target = json!({"projectId": scope.project, "lease": "lease-1"});
    let initial = hosted
        .invoke("read_viewport_document", target)
        .await
        .unwrap();
    let first_id = initial["elements"][0]["id"].as_str().unwrap().to_owned();
    let item = |x: f64, y: f64, w: f64, h: f64, rot: f64, fill: &str| json!({ "elementId": null, "x": x, "y": y, "width": w, "height": h, "rotation": rot, "fill": fill, "stackingPosition": null });
    let created = hosted
        .invoke(
            "create_viewport_elements",
            json!({
                "projectId": scope.project, "lease": "lease-1", "revision": 1,
                "elements": [item(160.0, 100.0, 100.0, 80.0, 15.0, "#00ff00"), item(300.0, 140.0, 90.0, 70.0, 0.0, "#0000ff")]
            }),
        )
        .await
        .unwrap();
    let second_id = created["elementIds"][0].as_str().unwrap().to_owned();
    let third_id = created["elementIds"][1].as_str().unwrap().to_owned();
    hosted
        .invoke(
            "set_viewport_selection",
            json!({"projectId": scope.project, "lease": "lease-1", "elementIds": [first_id, second_id, third_id]}),
        )
        .await
        .unwrap();
    graphics.calls();

    let tr = |id: &str, x: f64, y: f64, w: f64, h: f64, rot: f64| json!({ "elementId": id, "x": x, "y": y, "width": w, "height": h, "rotation": rot });
    // Out-of-bounds transform in any member is rejected before reaching the graphics host.
    let invalid = hosted
        .invoke(
            "commit_viewport_transforms",
            json!({
                "projectId": scope.project, "lease": "lease-1", "revision": 2,
                "transforms": [tr(&first_id, 32700.0, 64.0, 240.0, 160.0, 0.0), tr(&second_id, 160.0, 100.0, 100.0, 80.0, 15.0)]
            }),
        )
        .await;
    invalid.unwrap_err();
    assert_eq!(graphics.calls(), Vec::new());

    // Live preview shifts all three shapes and the aggregate outline in one draw call.
    let moved = json!([
        tr(&first_id, 104.0, 84.0, 240.0, 160.0, 0.0),
        tr(&second_id, 200.0, 120.0, 100.0, 80.0, 15.0),
        tr(&third_id, 340.0, 160.0, 90.0, 70.0, 0.0)
    ]);
    hosted
        .invoke(
            "set_viewport_transforms",
            json!({ "projectId": scope.project, "lease": "lease-1", "revision": 2, "transforms": moved }),
        )
        .await
        .unwrap();
    let previewed = drawn_scene(&graphics);
    let [
        GraphicsShape::Rectangle(r1),
        GraphicsShape::Rectangle(r2),
        GraphicsShape::Rectangle(r3),
    ] = previewed.shapes.as_slice()
    else {
        panic!("expected three shapes");
    };
    assert_eq!(
        [r1.x, r1.y, r2.x, r2.y, r3.x, r3.y],
        [104.0, 84.0, 200.0, 120.0, 340.0, 160.0]
    );

    // Clearing the preview with an empty transform list redraws the confirmed coordinates.
    hosted
        .invoke(
            "set_viewport_transforms",
            json!({ "projectId": scope.project, "lease": "lease-1", "revision": 2, "transforms": [] }),
        )
        .await
        .unwrap();
    let GraphicsShape::Rectangle(restored_first) = drawn_scene(&graphics).shapes[0];
    assert_eq!([restored_first.x, restored_first.y], [64.0, 64.0]);

    // Committing updates all three elements in one revision bump.
    let saved = hosted
        .invoke(
            "commit_viewport_transforms",
            json!({ "projectId": scope.project, "lease": "lease-1", "revision": 2, "transforms": moved }),
        )
        .await
        .unwrap();
    assert_eq!(saved["revision"], 3);
    assert_eq!(saved["elements"][0]["x"], 104.0);
    assert_eq!(saved["elements"][1]["x"], 200.0);
    assert_eq!(saved["elements"][2]["x"], 340.0);
}

#[tokio::test]
async fn set_viewport_guides_draws_clears_and_validates_without_changing_document() {
    use mannie_plugin_sdk::services::graphics::GraphicsOverlay;

    let graphics = RecordingGraphics::default();
    let hosted = HostedPlugin::new(mannie_plugin(), graphics.options()).await;
    hosted.turn_on().await;

    let (_viewport, scope, _) = open_viewport(&hosted, &graphics).await;
    let target = json!({"projectId": scope.project, "lease": "lease-1"});
    let initial = hosted
        .invoke("read_viewport_document", target.clone())
        .await
        .unwrap();
    graphics.calls();

    // Out-of-bounds guides are refused at validation before reaching the graphics host.
    let invalid = hosted
        .invoke(
            "set_viewport_guides",
            json!({
                "projectId": scope.project, "lease": "lease-1",
                "guides": [{ "x1": -40000.0, "y1": 0.0, "x2": 100.0, "y2": 0.0 }]
            }),
        )
        .await;
    invalid.unwrap_err();
    assert_eq!(graphics.calls(), Vec::new());

    hosted
        .invoke(
            "set_viewport_guides",
            json!({
                "projectId": scope.project, "lease": "lease-1",
                "guides": [{ "x1": 64.0, "y1": 0.0, "x2": 64.0, "y2": 400.0 }]
            }),
        )
        .await
        .unwrap();
    let with_guide = drawn_scene(&graphics);
    let Some(GraphicsOverlay::Line(line)) = with_guide.overlays.last() else {
        panic!("expected guide line overlay, got {:?}", with_guide.overlays);
    };
    assert_eq!(
        [line.x1, line.y1, line.x2, line.y2],
        [64.0, 0.0, 64.0, 400.0]
    );

    hosted
        .invoke(
            "set_viewport_guides",
            json!({ "projectId": scope.project, "lease": "lease-1", "guides": [] }),
        )
        .await
        .unwrap();
    let cleared = drawn_scene(&graphics);
    assert_eq!(cleared.overlays, Vec::new());

    let after = hosted
        .invoke("read_viewport_document", target)
        .await
        .unwrap();
    assert_eq!(after["revision"], initial["revision"]);
}
