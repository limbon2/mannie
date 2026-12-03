//! Designer projects and their canvas documents (Designer ADR-0001 and ADR-0002).

use std::collections::HashSet;
use std::sync::Arc;

use mannie_plugin_sdk::services::graphics::MAX_SHAPES;
use mannie_plugin_sdk::services::store::{
    Constraint, Durability, Expect, Migration, ModuleStoreApi, Row, Statement, StoreError,
    StoreModule, WriteBatch,
};

use crate::document::{
    DocumentEdit, DocumentElement, DocumentFailure, DocumentSnapshot, ElementTransform, hue_to_fill,
};

/// The prefix of the plugin's tables, which names its module of the store.
pub(crate) const PREFIX: &str = "designer";

/// The code of a name that another project has.
pub(crate) const NAME_TAKEN: &str = "name_taken";

const PROJECT_MIGRATION: Migration = Migration::new(
    1,
    "create the table of the projects",
    "CREATE TABLE designer_projects (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        created_at INTEGER NOT NULL
    ) STRICT",
);

const MIGRATIONS: &[Migration] = &[
    PROJECT_MIGRATION,
    Migration::new(
        2,
        "keep the elements and revision of a project's canvas",
        "ALTER TABLE designer_projects ADD COLUMN document_revision INTEGER NOT NULL DEFAULT 0
            CHECK (document_revision BETWEEN 0 AND 4294967295);
         CREATE TABLE designer_elements (
            id TEXT PRIMARY KEY NOT NULL,
            project_id TEXT NOT NULL REFERENCES designer_projects (id) ON DELETE CASCADE,
            x REAL NOT NULL CHECK (x BETWEEN -32768 AND 32768),
            y REAL NOT NULL CHECK (y BETWEEN -32768 AND 32768),
            width REAL NOT NULL CHECK (width >= 1 AND x + width <= 32768),
            height REAL NOT NULL CHECK (height >= 1 AND y + height <= 32768),
            hue INTEGER NOT NULL CHECK (hue BETWEEN 0 AND 360),
            stacking_position INTEGER NOT NULL CHECK (stacking_position >= 0),
            created_at INTEGER NOT NULL
         ) STRICT;
         CREATE INDEX designer_elements_by_project_order
            ON designer_elements (project_id, stacking_position)",
    ),
    Migration::new(
        3,
        "keep the rotation angle of each canvas element",
        "ALTER TABLE designer_elements ADD COLUMN rotation REAL NOT NULL DEFAULT 0
            CHECK (rotation >= 0 AND rotation < 360)",
    ),
    Migration::new(
        4,
        "keep the sRGB hex fill color of each canvas element",
        "ALTER TABLE designer_elements ADD COLUMN fill TEXT
            CHECK (fill IS NULL OR (length(fill) = 7 AND fill GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]'))",
    ),
];

const SELECT_PROJECTS: &str =
    "SELECT id, name, created_at FROM designer_projects ORDER BY created_at DESC, id DESC";

const INSERT_PROJECT: &str =
    "INSERT INTO designer_projects (id, name, created_at) VALUES (?1, ?2, ?3)";

// The left join distinguishes a missing project, an unopened document, and an
// initialized document with zero or more elements in one consistent read.
const SELECT_DOCUMENT: &str =
    "SELECT p.document_revision, e.id, e.x, e.y, e.width, e.height, e.hue, e.rotation, e.fill
    FROM designer_projects p LEFT JOIN designer_elements e ON e.project_id = p.id
    WHERE p.id = ?1 ORDER BY e.stacking_position, e.id";
const ADVANCE_REVISION: &str =
    "UPDATE designer_projects SET document_revision = document_revision + 1
    WHERE id = ?1 AND document_revision = ?2";
const INSERT_ELEMENT: &str = "INSERT INTO designer_elements
    (id, project_id, x, y, width, height, hue, rotation, fill, stacking_position, created_at)
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10)";
const SHIFT_STACKING_UP: &str = "UPDATE designer_elements
    SET stacking_position = stacking_position + 1
    WHERE project_id = ?1 AND stacking_position >= ?2";
const DELETE_ELEMENT: &str = "DELETE FROM designer_elements WHERE project_id = ?1 AND id = ?2";
const SHIFT_STACKING_DOWN: &str = "UPDATE designer_elements
    SET stacking_position = stacking_position - 1
    WHERE project_id = ?1 AND stacking_position > ?2";
const SET_FILL: &str = "UPDATE designer_elements SET fill = ?3 WHERE project_id = ?1 AND id = ?2";
const SET_GEOMETRY: &str = "UPDATE designer_elements SET x = ?3, y = ?4, width = ?5, height = ?6
    WHERE project_id = ?1 AND id = ?2";
const SET_ROTATION: &str =
    "UPDATE designer_elements SET rotation = ?3 WHERE project_id = ?1 AND id = ?2";
const SET_TRANSFORM: &str = "UPDATE designer_elements
    SET x = ?3, y = ?4, width = ?5, height = ?6, rotation = ?7
    WHERE project_id = ?1 AND id = ?2";
const SET_STACKING_POSITION: &str =
    "UPDATE designer_elements SET stacking_position = ?3 WHERE project_id = ?1 AND id = ?2";

pub(crate) const MODULE: StoreModule = StoreModule::new(
    PREFIX,
    MIGRATIONS,
    &[
        SELECT_PROJECTS,
        INSERT_PROJECT,
        SELECT_DOCUMENT,
        ADVANCE_REVISION,
        INSERT_ELEMENT,
        SHIFT_STACKING_UP,
        DELETE_ELEMENT,
        SHIFT_STACKING_DOWN,
        SET_FILL,
        SET_GEOMETRY,
        SET_ROTATION,
        SET_TRANSFORM,
        SET_STACKING_POSITION,
    ],
);

/// A project as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectRecord {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) created_at: i64,
}

fn project_of(row: &Row) -> Result<ProjectRecord, StoreError> {
    Ok(ProjectRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        created_at: row.get(2)?,
    })
}

fn revision_batch(project_id: &str, revision: u32) -> WriteBatch {
    let advance = Statement::new(ADVANCE_REVISION)
        .bind(project_id)
        .bind(revision);
    WriteBatch::new().push(advance, Expect::Changes(1))
}

fn insert_element_statement(
    project_id: &str,
    element: &DocumentElement,
    stacking_position: u32,
    created_at: i64,
) -> Statement {
    let rotation = if element.rotation == 0.0 {
        0.0
    } else {
        element.rotation
    };

    Statement::new(INSERT_ELEMENT)
        .bind(element.id.as_str())
        .bind(project_id)
        .bind(element.x)
        .bind(element.y)
        .bind(element.width)
        .bind(element.height)
        .bind(rotation)
        .bind(element.fill.as_str())
        .bind(stacking_position)
        .bind(created_at)
}

/// Why the store refused a write that the plugin maps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WriteFailure {
    /// A constraint that the batch mapped failed, with the plugin's code.
    Constraint(&'static str),
    /// The store failed.
    Store(StoreError),
}

impl From<StoreError> for WriteFailure {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Constraint { code } => Self::Constraint(code),
            other => Self::Store(other),
        }
    }
}

/// The plugin's table, through its module of the store.
#[derive(Debug, Clone)]
pub(crate) struct DesignerStore {
    api: Arc<dyn ModuleStoreApi>,
}

impl DesignerStore {
    pub(crate) fn new(api: Arc<dyn ModuleStoreApi>) -> Self {
        Self { api }
    }

    /// Every project, the newest first.
    pub(crate) async fn projects(&self) -> Result<Vec<ProjectRecord>, WriteFailure> {
        let rows = self.api.query(Statement::new(SELECT_PROJECTS)).await?;
        rows.iter()
            .map(project_of)
            .collect::<Result<_, _>>()
            .map_err(WriteFailure::from)
    }

    pub(crate) async fn insert_project(&self, project: &ProjectRecord) -> Result<(), WriteFailure> {
        let insert = Statement::new(INSERT_PROJECT)
            .bind(project.id.as_str())
            .bind(project.name.as_str())
            .bind(project.created_at);
        let batch = WriteBatch::new()
            .push(insert, Expect::Changes(1))
            .on_constraint(
                Constraint::Key {
                    table: "designer_projects",
                    columns: &["name"],
                },
                NAME_TAKEN,
            );
        self.api
            .write(batch, Durability::Full)
            .await
            .map(drop)
            .map_err(WriteFailure::from)
    }

    /// Only an uninitialized project returns None. An initialized document with
    /// zero elements stays empty instead of seeding a new rectangle (Designer ADR-0002).
    async fn read_document(
        &self,
        project_id: &str,
    ) -> Result<Option<DocumentSnapshot>, DocumentFailure> {
        let query = Statement::new(SELECT_DOCUMENT).bind(project_id);
        let rows = self.api.query(query).await?;

        let Some(first) = rows.first() else {
            return Err(DocumentFailure::ProjectMissing);
        };
        if rows.len() > MAX_SHAPES {
            return Err(DocumentFailure::StorageFailed);
        }

        let revision = first.get::<u32>(0)?;
        let first_id = first.get::<Option<String>>(1)?;
        let no_elements = rows.len() == 1 && first_id.is_none();

        if no_elements {
            if revision == 0 {
                return Ok(None);
            }

            return Ok(Some(DocumentSnapshot {
                revision,
                elements: Vec::new(),
            }));
        }

        if revision == 0 {
            return Err(DocumentFailure::StorageFailed);
        }

        let mut elements = Vec::with_capacity(rows.len());
        for row in &rows {
            let legacy_hue = u16::try_from(row.get::<u32>(6)?)
                .map_err(|_out_of_range| StoreError::InvalidValue { column: 6 })?;
            let fill = match row.get::<Option<String>>(8)? {
                Some(hex) => hex,
                None => hue_to_fill(legacy_hue),
            };
            let element = DocumentElement {
                id: row
                    .get::<Option<String>>(1)?
                    .ok_or(DocumentFailure::StorageFailed)?,
                x: row.get(2)?,
                y: row.get(3)?,
                width: row.get(4)?,
                height: row.get(5)?,
                rotation: row.get(7)?,
                fill,
            };

            if !element.valid() {
                return Err(DocumentFailure::StorageFailed);
            }

            elements.push(element);
        }

        Ok(Some(DocumentSnapshot { revision, elements }))
    }

    pub(crate) async fn document(
        &self,
        project_id: &str,
        created_at: i64,
    ) -> Result<DocumentSnapshot, DocumentFailure> {
        if let Some(document) = self.read_document(project_id).await? {
            return Ok(document);
        }

        let element = DocumentElement::seed();
        let insert = insert_element_statement(project_id, &element, 0, created_at);
        let batch = revision_batch(project_id, 0).push(insert, Expect::Changes(1));

        match self.api.write(batch, Durability::Full).await {
            Ok(_) => Ok(DocumentSnapshot {
                revision: 1,
                elements: vec![element],
            }),
            // A concurrent first open has already seeded the document.
            Err(StoreError::Expectation { index: 0 }) => self
                .read_document(project_id)
                .await?
                .ok_or(DocumentFailure::StorageFailed),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) async fn edit_document(
        &self,
        project_id: &str,
        confirmed: &DocumentSnapshot,
        element_id: &str,
        edit: DocumentEdit,
    ) -> Result<DocumentSnapshot, DocumentFailure> {
        if confirmed.element(element_id).is_none() {
            return Err(DocumentFailure::StaleRevision);
        }

        let revision = confirmed
            .revision
            .checked_add(1)
            .ok_or(DocumentFailure::StorageFailed)?;

        let update = match &edit {
            DocumentEdit::Fill(fill) => Statement::new(SET_FILL)
                .bind(project_id)
                .bind(element_id)
                .bind(fill.as_str()),
            DocumentEdit::Geometry(geometry) => Statement::new(SET_GEOMETRY)
                .bind(project_id)
                .bind(element_id)
                .bind(geometry.x)
                .bind(geometry.y)
                .bind(geometry.width)
                .bind(geometry.height),
            DocumentEdit::Rotation(rotation) => Statement::new(SET_ROTATION)
                .bind(project_id)
                .bind(element_id)
                .bind(if *rotation == 0.0 { 0.0 } else { *rotation }),
        };
        let batch = revision_batch(project_id, confirmed.revision).push(update, Expect::Changes(1));

        match self.api.write(batch, Durability::Full).await {
            Ok(_) => {
                let mut next = confirmed.clone();
                next.revision = revision;
                if let Some(element) = next.element_mut(element_id) {
                    edit.apply(element);
                }

                Ok(next)
            }
            Err(StoreError::Expectation { .. }) => Err(DocumentFailure::StaleRevision),
            Err(error) => Err(error.into()),
        }
    }

    /// Updates geometry and rotation for one or more elements in one atomic transaction.
    pub(crate) async fn edit_transforms(
        &self,
        project_id: &str,
        confirmed: &DocumentSnapshot,
        transforms: &[ElementTransform],
    ) -> Result<DocumentSnapshot, DocumentFailure> {
        if transforms.is_empty() {
            return Err(DocumentFailure::StaleRevision);
        }

        let mut seen = HashSet::with_capacity(transforms.len());
        let mut all_unchanged = true;
        for transform in transforms {
            if !transform.valid() {
                return Err(DocumentFailure::StorageFailed);
            }
            if !seen.insert(transform.element_id.as_str()) {
                return Err(DocumentFailure::StaleRevision);
            }

            let current = confirmed
                .element(&transform.element_id)
                .ok_or(DocumentFailure::StaleRevision)?;
            if !transform.matches(current) {
                all_unchanged = false;
            }
        }

        if all_unchanged {
            return Ok(confirmed.clone());
        }

        let revision = confirmed
            .revision
            .checked_add(1)
            .ok_or(DocumentFailure::StorageFailed)?;

        let mut batch = revision_batch(project_id, confirmed.revision);
        for transform in transforms {
            let update = Statement::new(SET_TRANSFORM)
                .bind(project_id)
                .bind(transform.element_id.as_str())
                .bind(transform.x)
                .bind(transform.y)
                .bind(transform.width)
                .bind(transform.height)
                .bind(transform.normalized_rotation());
            batch = batch.push(update, Expect::Changes(1));
        }

        match self.api.write(batch, Durability::Full).await {
            Ok(_) => {
                let mut next = confirmed.clone();
                next.revision = revision;
                for transform in transforms {
                    if let Some(element) = next.element_mut(&transform.element_id) {
                        transform.apply(element);
                    }
                }

                Ok(next)
            }
            Err(StoreError::Expectation { .. }) => Err(DocumentFailure::StaleRevision),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) async fn create_element(
        &self,
        project_id: &str,
        confirmed: &DocumentSnapshot,
        element: DocumentElement,
        index: Option<usize>,
        created_at: i64,
    ) -> Result<DocumentSnapshot, DocumentFailure> {
        if confirmed.elements.len() >= MAX_SHAPES {
            return Err(DocumentFailure::ElementLimitReached);
        }
        if !element.valid() {
            return Err(DocumentFailure::StorageFailed);
        }
        if confirmed.element(&element.id).is_some() {
            return Err(DocumentFailure::StaleRevision);
        }

        let revision = confirmed
            .revision
            .checked_add(1)
            .ok_or(DocumentFailure::StorageFailed)?;

        let insert_at = index
            .unwrap_or(confirmed.elements.len())
            .min(confirmed.elements.len());
        let stacking_position =
            u32::try_from(insert_at).map_err(|_out_of_range| DocumentFailure::StorageFailed)?;

        let mut batch = revision_batch(project_id, confirmed.revision);
        if insert_at < confirmed.elements.len() {
            let shift = Statement::new(SHIFT_STACKING_UP)
                .bind(project_id)
                .bind(stacking_position);
            batch = batch.push(shift, Expect::Any);
        }

        let insert = insert_element_statement(project_id, &element, stacking_position, created_at);
        batch = batch.push(insert, Expect::Changes(1));

        match self.api.write(batch, Durability::Full).await {
            Ok(_) => {
                let mut elements = confirmed.elements.clone();
                elements.insert(insert_at, element);
                Ok(DocumentSnapshot { revision, elements })
            }
            Err(StoreError::Expectation { .. }) => Err(DocumentFailure::StaleRevision),
            Err(error) => Err(error.into()),
        }
    }

    /// Inserts or restores one or more elements at exact stacking positions in one transaction.
    pub(crate) async fn create_elements(
        &self,
        project_id: &str,
        confirmed: &DocumentSnapshot,
        items: Vec<(Option<usize>, DocumentElement)>,
        created_at: i64,
    ) -> Result<DocumentSnapshot, DocumentFailure> {
        if items.is_empty() {
            return Err(DocumentFailure::StaleRevision);
        }
        if confirmed.elements.len().saturating_add(items.len()) > MAX_SHAPES {
            return Err(DocumentFailure::ElementLimitReached);
        }

        let mut new_ids = HashSet::with_capacity(items.len());
        for (_, element) in &items {
            if !element.valid() {
                return Err(DocumentFailure::StorageFailed);
            }
            let already_exists = confirmed.element(&element.id).is_some();
            let duplicated_in_batch = !new_ids.insert(element.id.clone());
            if already_exists || duplicated_in_batch {
                return Err(DocumentFailure::StaleRevision);
            }
        }

        let revision = confirmed
            .revision
            .checked_add(1)
            .ok_or(DocumentFailure::StorageFailed)?;

        let mut indexed: Vec<(usize, DocumentElement)> = Vec::new();
        let mut appended: Vec<DocumentElement> = Vec::new();
        for (position, element) in items {
            if let Some(index) = position {
                indexed.push((index, element));
            } else {
                appended.push(element);
            }
        }
        indexed.sort_by_key(|(index, _)| *index);

        let mut final_elements = confirmed.elements.clone();
        for (index, element) in indexed {
            let clamped = index.min(final_elements.len());
            final_elements.insert(clamped, element);
        }
        final_elements.extend(appended);

        let mut batch = revision_batch(project_id, confirmed.revision);
        for (index, element) in final_elements.iter().enumerate() {
            let stacking_position =
                u32::try_from(index).map_err(|_out_of_range| DocumentFailure::StorageFailed)?;
            if new_ids.contains(&element.id) {
                let insert =
                    insert_element_statement(project_id, element, stacking_position, created_at);
                batch = batch.push(insert, Expect::Changes(1));
            } else if confirmed.index_of(&element.id) != Some(index) {
                let update = Statement::new(SET_STACKING_POSITION)
                    .bind(project_id)
                    .bind(element.id.as_str())
                    .bind(stacking_position);
                batch = batch.push(update, Expect::Changes(1));
            }
        }

        match self.api.write(batch, Durability::Full).await {
            Ok(_) => Ok(DocumentSnapshot {
                revision,
                elements: final_elements,
            }),
            Err(StoreError::Expectation { .. }) => Err(DocumentFailure::StaleRevision),
            Err(error) => Err(error.into()),
        }
    }

    /// Removes the requested elements in one erasing transaction (Designer ADR-0002, ADR-0048).
    pub(crate) async fn delete_elements(
        &self,
        project_id: &str,
        confirmed: &DocumentSnapshot,
        element_ids: &[String],
    ) -> Result<DocumentSnapshot, DocumentFailure> {
        if element_ids.is_empty() {
            return Err(DocumentFailure::StaleRevision);
        }

        let mut indices = Vec::with_capacity(element_ids.len());
        let mut seen = HashSet::with_capacity(element_ids.len());
        for id in element_ids {
            if !seen.insert(id.as_str()) {
                return Err(DocumentFailure::StaleRevision);
            }

            let index = confirmed
                .index_of(id)
                .ok_or(DocumentFailure::StaleRevision)?;
            indices.push((index, id.as_str()));
        }

        // Delete from highest stacking position downward so each shift keeps positions dense.
        indices.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.0));

        let revision = confirmed
            .revision
            .checked_add(1)
            .ok_or(DocumentFailure::StorageFailed)?;

        let mut batch = revision_batch(project_id, confirmed.revision);
        for (index, id) in &indices {
            let delete = Statement::new(DELETE_ELEMENT).bind(project_id).bind(*id);
            batch = batch.push(delete, Expect::Changes(1));

            let stacking_position =
                u32::try_from(*index).map_err(|_out_of_range| DocumentFailure::StorageFailed)?;
            let shift = Statement::new(SHIFT_STACKING_DOWN)
                .bind(project_id)
                .bind(stacking_position);
            batch = batch.push(shift, Expect::Any);
        }

        match self.api.write(batch, Durability::Erase).await {
            Ok(_) => {
                let elements = confirmed
                    .elements
                    .iter()
                    .filter(|element| !seen.contains(element.id.as_str()))
                    .cloned()
                    .collect();
                Ok(DocumentSnapshot { revision, elements })
            }
            Err(StoreError::Expectation { .. }) => Err(DocumentFailure::StaleRevision),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) async fn reorder_elements(
        &self,
        project_id: &str,
        confirmed: &DocumentSnapshot,
        order: &[String],
    ) -> Result<DocumentSnapshot, DocumentFailure> {
        if order.len() != confirmed.elements.len() {
            return Err(DocumentFailure::StaleRevision);
        }

        let mut reordered = Vec::with_capacity(order.len());
        let mut seen = HashSet::with_capacity(order.len());
        for id in order {
            if !seen.insert(id.as_str()) {
                return Err(DocumentFailure::StaleRevision);
            }

            let element = confirmed
                .element(id)
                .ok_or(DocumentFailure::StaleRevision)?;
            reordered.push(element.clone());
        }

        let unchanged = confirmed
            .elements
            .iter()
            .zip(order)
            .all(|(element, id)| element.id == *id);
        if unchanged {
            return Ok(confirmed.clone());
        }

        let revision = confirmed
            .revision
            .checked_add(1)
            .ok_or(DocumentFailure::StorageFailed)?;

        let mut batch = revision_batch(project_id, confirmed.revision);
        for (index, id) in order.iter().enumerate() {
            let position =
                u32::try_from(index).map_err(|_out_of_range| DocumentFailure::StorageFailed)?;
            let update = Statement::new(SET_STACKING_POSITION)
                .bind(project_id)
                .bind(id.as_str())
                .bind(position);
            batch = batch.push(update, Expect::Changes(1));
        }

        match self.api.write(batch, Durability::Full).await {
            Ok(_) => Ok(DocumentSnapshot {
                revision,
                elements: reordered,
            }),
            Err(StoreError::Expectation { .. }) => Err(DocumentFailure::StaleRevision),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests;
