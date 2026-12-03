use std::path::Path;

use futures_util::future::join;
use mannie_plugin_harness::runtime::{Harness, open_store_with};
use mannie_plugin_harness::store::{PluginModule, Store};
use mannie_plugin_sdk::ids::PluginId;
use mannie_plugin_sdk::services::graphics::MAX_SHAPES;
use mannie_plugin_sdk::services::store::StoreModule;
use uuid::Uuid;

use super::{
    DesignerStore, INSERT_PROJECT, MODULE, PREFIX, PROJECT_MIGRATION, ProjectRecord,
    SELECT_PROJECTS,
};
use crate::document::{DocumentEdit, DocumentElement, DocumentFailure, RectangleGeometry};

const OLD_MODULE: StoreModule = StoreModule::new(
    PREFIX,
    &[PROJECT_MIGRATION],
    &[SELECT_PROJECTS, INSERT_PROJECT],
);
const FIRST: &str = "0199e0f2-0000-7000-8000-000000000001";
const SECOND: &str = "0199e0f2-0000-7000-8000-000000000002";

fn open(path: &Path, module: StoreModule) -> (Store, DesignerStore) {
    let id = PluginId::parse(PREFIX).unwrap();
    let store = open_store_with(path, vec![PluginModule::new(&id, module)]);
    let designer = DesignerStore::new(store.plugin_store(&id).unwrap());
    (store, designer)
}

async fn add_project(designer: &DesignerStore, id: &str) {
    designer
        .insert_project(&ProjectRecord {
            id: id.to_owned(),
            name: id.to_owned(),
            created_at: 1000,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_upgrade_and_concurrent_first_opens_keep_one_stable_rectangle() {
    let harness = Harness::start().await;
    let path = harness.data_folder().join("designer-upgrade.sqlite");
    {
        let (_store, previous) = open(&path, OLD_MODULE);

        add_project(&previous, FIRST).await;
    }

    let document = {
        let (_store, designer) = open(&path, MODULE);
        let (first, again) = join(
            designer.document(FIRST, 2000),
            designer.document(FIRST, 3000),
        )
        .await;
        let first = first.unwrap();
        assert_eq!(again.unwrap(), first);
        assert_eq!(first.revision, 1);
        assert_eq!(first.elements.len(), 1);
        let first_el = &first.elements[0];
        assert_eq!(first_el.fill, "#ff0000");
        assert_eq!(
            [first_el.x, first_el.y, first_el.width, first_el.height],
            [64.0, 64.0, 240.0, 160.0]
        );

        add_project(&designer, SECOND).await;

        let second = designer.document(SECOND, 4000).await.unwrap();
        assert_ne!(first.elements[0].id, second.elements[0].id);
        assert_eq!(
            designer
                .edit_document(
                    SECOND,
                    &first,
                    &first.elements[0].id,
                    DocumentEdit::Fill("#00ff00".to_owned())
                )
                .await,
            Err(DocumentFailure::StaleRevision)
        );

        let saved = designer
            .edit_document(
                FIRST,
                &first,
                &first.elements[0].id,
                DocumentEdit::Fill("#1e90ff".to_owned()),
            )
            .await
            .unwrap();
        assert_eq!(saved.revision, 2);
        assert_eq!(saved.elements[0].id, first.elements[0].id);
        assert_eq!(saved.elements[0].fill, "#1e90ff");
        assert_eq!(
            designer
                .edit_document(
                    FIRST,
                    &first,
                    &first.elements[0].id,
                    DocumentEdit::Fill("#0000ff".to_owned())
                )
                .await,
            Err(DocumentFailure::StaleRevision)
        );
        assert_eq!(designer.document(SECOND, 5000).await.unwrap(), second);
        let geometry = RectangleGeometry {
            x: -17.25,
            y: 32767.0,
            width: 32.5,
            height: 1.0,
        };
        let edit = DocumentEdit::Geometry(geometry);
        let moved = designer
            .edit_document(FIRST, &saved, &saved.elements[0].id, edit.clone())
            .await
            .unwrap();
        assert_eq!(moved.elements[0].geometry(), geometry);
        assert_eq!(moved.revision, 3);
        assert_eq!(
            designer
                .edit_document(FIRST, &saved, &saved.elements[0].id, edit)
                .await,
            Err(DocumentFailure::StaleRevision)
        );
        let rotated = designer
            .edit_document(
                FIRST,
                &moved,
                &moved.elements[0].id,
                DocumentEdit::Rotation(45.5),
            )
            .await
            .unwrap();
        assert_eq!(rotated.elements[0].rotation.to_bits(), 45.5_f64.to_bits());
        assert_eq!(rotated.revision, 4);
        assert_eq!(designer.document(SECOND, 5000).await.unwrap(), second);
        rotated
    };

    let (_store, reopened) = open(&path, MODULE);
    assert_eq!(document.elements[0].fill, "#1e90ff");
    assert_eq!(reopened.document(FIRST, 6000).await.unwrap(), document);
}

#[tokio::test]
async fn failed_writes_roll_back_the_revision_and_reads_never_reseed_initialized_content() {
    let harness = Harness::start().await;
    let path = harness.data_folder().join("designer-failures.sqlite");
    let (store, designer) = open(&path, MODULE);
    assert_eq!(
        designer.document(FIRST, 1000).await,
        Err(DocumentFailure::ProjectMissing)
    );
    add_project(&designer, FIRST).await;

    store
        .execute_unlisted(
            "CREATE TRIGGER refuse_seed BEFORE INSERT ON designer_elements
            BEGIN SELECT RAISE(ABORT, 'test seed failure'); END",
        )
        .await
        .unwrap();
    assert_eq!(
        designer.document(FIRST, 1000).await,
        Err(DocumentFailure::StorageFailed)
    );
    store
        .execute_unlisted("DROP TRIGGER refuse_seed")
        .await
        .unwrap();

    let initial = designer.document(FIRST, 1000).await.unwrap();
    assert_eq!(initial.revision, 1);
    let element_id = initial.elements[0].id.clone();
    store
        .execute_unlisted(
            "CREATE TRIGGER refuse_fill BEFORE UPDATE OF fill ON designer_elements
            BEGIN SELECT RAISE(ABORT, 'test write failure'); END",
        )
        .await
        .unwrap();

    assert_eq!(
        designer
            .edit_document(
                FIRST,
                &initial,
                &element_id,
                DocumentEdit::Fill("#0000ff".to_owned())
            )
            .await,
        Err(DocumentFailure::StorageFailed)
    );
    assert_eq!(designer.document(FIRST, 2000).await.unwrap(), initial);

    store
        .execute_unlisted("DROP TRIGGER refuse_fill")
        .await
        .unwrap();

    let saved = designer
        .edit_document(
            FIRST,
            &initial,
            &element_id,
            DocumentEdit::Fill("#0000ff".to_owned()),
        )
        .await
        .unwrap();
    assert_eq!(saved.elements[0].fill, "#0000ff");
    assert_eq!(saved.revision, 2);

    // A legacy upgraded row with fill = NULL falls back to its saved hue cleanly.
    store
        .execute_unlisted("UPDATE designer_elements SET hue = 120, fill = NULL")
        .await
        .unwrap();
    let legacy = designer.document(FIRST, 2500).await.unwrap();
    assert_eq!(legacy.elements[0].fill, "#00ff00");

    // An initialized document whose elements were removed stays empty and never reseeds (ADR-0002).
    let emptied = designer
        .delete_elements(FIRST, &legacy, std::slice::from_ref(&element_id))
        .await
        .unwrap();
    assert_eq!(emptied.revision, 3);
    assert_eq!(emptied.elements, Vec::new());
    assert_eq!(designer.document(FIRST, 3000).await.unwrap(), emptied);
    let rows = store
        .query_unlisted("SELECT id FROM designer_elements")
        .await
        .unwrap();
    assert_eq!(rows, []);
}

#[tokio::test]
async fn creates_orders_restores_and_erases_multiple_elements_within_the_scene_limit() {
    let harness = Harness::start().await;
    let path = harness.data_folder().join("designer-multi.sqlite");
    let erased_id = Uuid::now_v7().to_string();

    {
        let (_store, designer) = open(&path, MODULE);
        add_project(&designer, FIRST).await;

        let first = designer.document(FIRST, 1000).await.unwrap();
        let added = DocumentElement {
            id: erased_id.clone(),
            x: 88.0,
            y: 88.0,
            width: 120.0,
            height: 90.0,
            rotation: 15.0,
            fill: "#00ffff".to_owned(),
        };
        let with_two = designer
            .create_element(FIRST, &first, added.clone(), None, 2000)
            .await
            .unwrap();
        assert_eq!(with_two.revision, 2);
        assert_eq!(with_two.elements.len(), 2);
        assert_eq!(with_two.elements[1], added);

        // Inserting at index 0 places an element below the existing ones.
        let bottom = DocumentElement {
            x: 10.0,
            y: 10.0,
            width: 50.0,
            height: 50.0,
            fill: "#123456".to_owned(),
            ..DocumentElement::seed()
        };
        let with_three = designer
            .create_element(FIRST, &with_two, bottom.clone(), Some(0), 3000)
            .await
            .unwrap();
        assert_eq!(with_three.revision, 3);
        assert_eq!(
            with_three
                .elements
                .iter()
                .map(|el| el.id.as_str())
                .collect::<Vec<_>>(),
            vec![
                bottom.id.as_str(),
                first.elements[0].id.as_str(),
                added.id.as_str()
            ]
        );

        // Deleting the added element erases it and keeps stacking positions dense.
        let after_delete = designer
            .delete_elements(FIRST, &with_three, std::slice::from_ref(&erased_id))
            .await
            .unwrap();
        assert_eq!(after_delete.revision, 4);
        assert_eq!(
            after_delete
                .elements
                .iter()
                .map(|el| el.id.as_str())
                .collect::<Vec<_>>(),
            vec![bottom.id.as_str(), first.elements[0].id.as_str()]
        );
    }

    // Durability::Erase guarantees the deleted element's UUID is gone from the SQLite and WAL files.
    let db_bytes = std::fs::read(&path).unwrap();
    let wal_bytes = std::fs::read(path.with_extension("sqlite-wal")).unwrap_or_default();
    assert!(
        !db_bytes
            .windows(erased_id.len())
            .any(|window| window == erased_id.as_bytes()),
        "deleted element ID remained in database file"
    );
    assert!(
        !wal_bytes
            .windows(erased_id.len())
            .any(|window| window == erased_id.as_bytes()),
        "deleted element ID remained in WAL file"
    );

    // Rejecting past MAX_SHAPES returns ElementLimitReached.
    let (_store, designer) = open(&path, MODULE);
    let current = designer.document(FIRST, 4000).await.unwrap();
    let mut full = current.clone();
    while full.elements.len() < MAX_SHAPES {
        full.elements.push(DocumentElement::seed());
    }
    assert_eq!(
        designer
            .create_element(FIRST, &full, DocumentElement::seed(), None, 5000)
            .await,
        Err(DocumentFailure::ElementLimitReached)
    );
}

#[test]
fn a_document_rectangles_edges_and_fill_stay_within_the_limits() {
    let mut element = DocumentElement::seed();
    element.x = -32768.0;
    element.y = 32767.0;
    element.width = 65536.0;
    element.height = 1.0;
    element.fill = "#0a1b2c".to_owned();
    assert!(element.valid());

    for invalid in [
        DocumentElement {
            x: -32769.0,
            ..element.clone()
        },
        DocumentElement {
            width: 65537.0,
            ..element.clone()
        },
        DocumentElement {
            height: 2.0,
            ..element.clone()
        },
        DocumentElement {
            width: 0.9,
            ..element.clone()
        },
        DocumentElement {
            height: f64::NAN,
            ..element.clone()
        },
        DocumentElement {
            x: f64::INFINITY,
            ..element.clone()
        },
        DocumentElement {
            fill: "#FF0000".to_owned(),
            ..element.clone()
        },
        DocumentElement {
            fill: "ff0000".to_owned(),
            ..element.clone()
        },
        DocumentElement {
            fill: "#fff".to_owned(),
            ..element.clone()
        },
        DocumentElement {
            fill: "#12345g".to_owned(),
            ..element.clone()
        },
        DocumentElement {
            rotation: -1.0,
            ..element.clone()
        },
        DocumentElement {
            rotation: 360.0,
            ..element.clone()
        },
        DocumentElement {
            rotation: f64::NAN,
            ..element.clone()
        },
        DocumentElement {
            id: "invalid id".to_owned(),
            ..element
        },
    ] {
        assert!(!invalid.valid(), "{invalid:?}");
    }
}
