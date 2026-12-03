//! The status subscription owns the live edit target and its selection.
//! The host clips document geometry after transforming it (ADR-0087).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::{StreamExt as _, stream};
use mannie_plugin_sdk::ipc::PluginStream;
use mannie_plugin_sdk::services::graphics::{
    DOCUMENT_LIMIT, GraphicsApi, GraphicsColor, GraphicsEvent, GraphicsHandle, GraphicsLine,
    GraphicsOverlay, GraphicsPlacement, GraphicsRectangle, GraphicsScene, GraphicsShape,
    GraphicsTransform, GraphicsView, MAX_SHAPES,
};
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

use super::{
    CreateViewportElement, DeleteViewportElements, DraftRectangle, PlaceViewport,
    ReorderViewportElements, SetViewportColor, SetViewportDraftRectangle, SetViewportSelection,
    SetViewportView, ViewportError, ViewportGeometry, ViewportRotation, ViewportTarget,
};
use crate::document::{
    CreatedElement, DocumentEdit, DocumentElement, DocumentFailure, DocumentSnapshot,
    RectangleGeometry,
};
use crate::plugin::{DESIGNER, Projects};

const BACKGROUND: GraphicsColor = GraphicsColor::new(32, 34, 38);
const OUTLINE: GraphicsColor = GraphicsColor::new(255, 255, 255);
const HANDLE_FILL: GraphicsColor = GraphicsColor::new(255, 255, 255);
const HANDLE_STROKE: GraphicsColor = GraphicsColor::new(24, 24, 27);
const HANDLE_SIZE_CSS_PIXELS: f64 = 8.0;
const ROTATION_HANDLE_SIZE_CSS_PIXELS: f64 = 10.0;
const ROTATION_HANDLE_OFFSET_CSS_PIXELS: f64 = 24.0;

fn rotate_point(x: f64, y: f64, center_x: f64, center_y: f64, degrees: f64) -> (f64, f64) {
    if degrees == 0.0 {
        return (x, y);
    }

    let (sin, cos) = degrees.to_radians().sin_cos();
    let dx = x - center_x;
    let dy = y - center_y;
    let rx = (center_x + dx * cos - dy * sin).clamp(-DOCUMENT_LIMIT, DOCUMENT_LIMIT);
    let ry = (center_y + dx * sin + dy * cos).clamp(-DOCUMENT_LIMIT, DOCUMENT_LIMIT);
    (rx, ry)
}

/// Full saturation and value, including both red endpoints of the slider.
fn color(hue: u16) -> GraphicsColor {
    let hue = hue % 360;
    let rising = u8::try_from(((hue % 60) * 255 + 30) / 60)
        .expect("a fraction of a color channel fits in a byte");
    let falling = 255 - rising;
    let (red, green, blue) = match hue / 60 {
        0 => (255, rising, 0),
        1 => (falling, 255, 0),
        2 => (0, 255, rising),
        3 => (0, falling, 255),
        4 => (rising, 0, 255),
        _ => (255, 0, falling),
    };

    GraphicsColor::new(red, green, blue)
}

fn empty_scene() -> GraphicsScene {
    GraphicsScene::new(BACKGROUND, GraphicsTransform::IDENTITY, vec![], vec![])
}

fn validated_scene(scene: GraphicsScene) -> Result<GraphicsScene, ViewportError> {
    if !scene.valid() {
        return Err(ViewportError::RenderFailed);
    }

    Ok(scene)
}

fn push_single_selection_overlays(
    overlays: &mut Vec<GraphicsOverlay>,
    geometry: RectangleGeometry,
    rotation: f64,
) {
    let outline = GraphicsRectangle::new(
        geometry.x,
        geometry.y,
        geometry.width,
        geometry.height,
        OUTLINE,
    )
    .with_rotation(rotation);
    overlays.push(GraphicsOverlay::RectangleOutline(outline));

    let right = geometry.x + geometry.width;
    let bottom = geometry.y + geometry.height;
    let center_x = geometry.x + geometry.width / 2.0;
    let center_y = geometry.y + geometry.height / 2.0;
    let (top_x, top_y) = rotate_point(center_x, geometry.y, center_x, center_y, rotation);
    let (sin, cos) = rotation.to_radians().sin_cos();
    let stem_x = ROTATION_HANDLE_OFFSET_CSS_PIXELS * sin;
    let stem_y = -ROTATION_HANDLE_OFFSET_CSS_PIXELS * cos;

    overlays.push(GraphicsOverlay::Line(
        GraphicsLine::new(top_x, top_y, top_x, top_y, OUTLINE)
            .with_offsets((0.0, 0.0), (stem_x, stem_y)),
    ));

    for (x, y) in [
        (geometry.x, geometry.y),
        (right, geometry.y),
        (right, bottom),
        (geometry.x, bottom),
    ] {
        let (rx, ry) = rotate_point(x, y, center_x, center_y, rotation);

        overlays.push(GraphicsOverlay::Handle(
            GraphicsHandle::new(rx, ry, HANDLE_SIZE_CSS_PIXELS, HANDLE_FILL, HANDLE_STROKE)
                .with_rotation(rotation),
        ));
    }

    overlays.push(GraphicsOverlay::Handle(
        GraphicsHandle::new(
            top_x,
            top_y,
            ROTATION_HANDLE_SIZE_CSS_PIXELS,
            HANDLE_FILL,
            HANDLE_STROKE,
        )
        .with_offset(stem_x, stem_y)
        .with_round(true),
    ));
}

#[derive(Debug, Clone)]
struct ElementPreview {
    element_id: String,
    edit: DocumentEdit,
}

struct Canvas {
    document: Option<DocumentSnapshot>,
    writable: bool,
    preview: Option<ElementPreview>,
    draft_rectangle: Option<DraftRectangle>,
    selected: Option<String>,
    view: GraphicsTransform,
    placement: Option<GraphicsPlacement>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            document: None,
            writable: false,
            preview: None,
            draft_rectangle: None,
            selected: None,
            view: GraphicsTransform::IDENTITY,
            placement: None,
        }
    }
}

impl Canvas {
    fn scene(&self, preview: Option<&ElementPreview>) -> GraphicsScene {
        Self::scene_for(
            self.document.as_ref(),
            preview,
            self.draft_rectangle,
            self.selected.as_deref(),
            self.view,
        )
    }

    fn scene_with_selection(
        &self,
        preview: Option<&ElementPreview>,
        selected: Option<&str>,
    ) -> GraphicsScene {
        Self::scene_for(
            self.document.as_ref(),
            preview,
            self.draft_rectangle,
            selected,
            self.view,
        )
    }

    fn scene_for(
        document: Option<&DocumentSnapshot>,
        preview: Option<&ElementPreview>,
        draft_rectangle: Option<DraftRectangle>,
        selected: Option<&str>,
        view: GraphicsTransform,
    ) -> GraphicsScene {
        let mut scene = GraphicsScene::new(BACKGROUND, view, vec![], vec![]);

        let Some(document) = document else {
            return scene;
        };

        let mut selected_target: Option<(RectangleGeometry, f64)> = None;

        for element in &document.elements {
            let matching_edit = preview
                .filter(|active| active.element_id == element.id)
                .map(|active| active.edit);
            let (geometry, hue, rotation) = match matching_edit {
                Some(DocumentEdit::Geometry(geometry)) => (geometry, element.hue, element.rotation),
                Some(DocumentEdit::Hue(hue)) => (element.geometry(), hue, element.rotation),
                Some(DocumentEdit::Rotation(rotation)) => {
                    (element.geometry(), element.hue, rotation)
                }
                None => (element.geometry(), element.hue, element.rotation),
            };
            let rectangle = GraphicsRectangle::new(
                geometry.x,
                geometry.y,
                geometry.width,
                geometry.height,
                color(hue),
            )
            .with_rotation(rotation);
            scene.shapes.push(GraphicsShape::Rectangle(rectangle));

            if selected == Some(element.id.as_str()) {
                selected_target = Some((geometry, rotation));
            }
        }

        if let Some(draft) = draft_rectangle {
            let draft_fill = GraphicsRectangle::new(
                draft.x,
                draft.y,
                draft.width,
                draft.height,
                color(draft.hue),
            );
            let draft_outline =
                GraphicsRectangle::new(draft.x, draft.y, draft.width, draft.height, OUTLINE);
            if scene.shapes.len() < MAX_SHAPES {
                scene.shapes.push(GraphicsShape::Rectangle(draft_fill));
            }
            scene
                .overlays
                .push(GraphicsOverlay::RectangleOutline(draft_outline));
        }

        if let Some((geometry, rotation)) = selected_target {
            push_single_selection_overlays(&mut scene.overlays, geometry, rotation);
        }

        scene
    }
}

struct Surface {
    scope: GraphicsView,
    lease: String,
    canvas: AsyncMutex<Canvas>,
}

impl Surface {
    async fn confirmed_document<'a>(
        &self,
        graphics: &dyn GraphicsApi,
        canvas: &'a mut Canvas,
        revision: u32,
    ) -> Result<&'a DocumentSnapshot, ViewportError> {
        let document = canvas
            .document
            .as_ref()
            .ok_or(ViewportError::StaleRevision)?;

        let matches_revision = canvas.writable && document.revision == revision;
        if matches_revision {
            return Ok(document);
        }

        canvas.preview = None;
        canvas.writable = false;
        self.draw(graphics, canvas.scene(None)).await?;
        Err(ViewportError::StaleRevision)
    }

    async fn confirmed_edit<'a>(
        &self,
        graphics: &dyn GraphicsApi,
        canvas: &'a mut Canvas,
        element_id: &str,
        revision: u32,
    ) -> Result<&'a DocumentSnapshot, ViewportError> {
        let document = canvas
            .document
            .as_ref()
            .ok_or(ViewportError::StaleRevision)?;

        let matches_revision = canvas.writable && document.revision == revision;
        let element_exists = document.element(element_id).is_some();
        if matches_revision && element_exists {
            return Ok(document);
        }

        canvas.preview = None;
        canvas.writable = false;
        self.draw(graphics, canvas.scene(None)).await?;
        Err(ViewportError::StaleRevision)
    }

    async fn preview(
        &self,
        graphics: &dyn GraphicsApi,
        canvas: &mut Canvas,
        preview: ElementPreview,
    ) -> Result<(), ViewportError> {
        self.draw(graphics, canvas.scene(Some(&preview))).await?;
        canvas.preview = Some(preview);
        Ok(())
    }

    async fn draw(
        &self,
        graphics: &dyn GraphicsApi,
        scene: GraphicsScene,
    ) -> Result<(), ViewportError> {
        Ok(graphics
            .draw(
                self.scope.clone(),
                self.lease.clone(),
                validated_scene(scene)?,
            )
            .await?)
    }

    async fn place(
        &self,
        graphics: &dyn GraphicsApi,
        placement: GraphicsPlacement,
    ) -> Result<(), ViewportError> {
        Ok(graphics
            .place(self.scope.clone(), self.lease.clone(), placement)
            .await?)
    }
}

type ActiveSurface = Arc<Mutex<Option<Arc<Surface>>>>;

fn active(surface: &ActiveSurface) -> MutexGuard<'_, Option<Arc<Surface>>> {
    surface.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Dropping a subscription revokes edit authority even if a command is
/// waiting for the previous operation or the native service to finish.
struct Subscription {
    active: ActiveSurface,
    scope: GraphicsView,
    lease: Option<String>,
}

impl Subscription {
    fn receive(&mut self, event: &GraphicsEvent) {
        match event {
            GraphicsEvent::Ready { lease } => {
                self.lease = Some(lease.clone());
                *active(&self.active) = Some(Arc::new(Surface {
                    scope: self.scope.clone(),
                    lease: lease.clone(),
                    canvas: AsyncMutex::default(),
                }));
            }
            GraphicsEvent::Failed { .. } => self.revoke(),
        }
    }

    fn revoke(&mut self) {
        let mut current = active(&self.active);

        if current
            .as_ref()
            .is_some_and(|surface| Some(&surface.lease) == self.lease.as_ref())
        {
            current.take();
        }

        self.lease = None;
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.revoke();
    }
}

pub(super) struct Viewports {
    projects: Arc<Projects>,
    graphics: Arc<dyn GraphicsApi>,
    active: ActiveSurface,
    // Serialize storage across a lease replacement. A newly opened lease
    // must observe any commit admitted before the old lease closed.
    confirmed: Arc<AsyncMutex<HashMap<String, DocumentSnapshot>>>,
}

impl Viewports {
    pub(super) fn new(projects: Arc<Projects>, graphics: Arc<dyn GraphicsApi>) -> Self {
        Self {
            projects,
            graphics,
            active: ActiveSurface::default(),
            confirmed: Arc::default(),
        }
    }

    pub(super) async fn open(
        &self,
        project: String,
    ) -> Result<PluginStream<GraphicsEvent>, ViewportError> {
        if !self.projects.contains(&project) {
            return Err(ViewportError::ProjectMissing);
        }

        let scope = GraphicsView::new(DESIGNER, project);
        let events = self
            .graphics
            .open(scope.clone(), validated_scene(empty_scene())?)
            .await?;

        let subscription = Subscription {
            active: Arc::clone(&self.active),
            scope,
            lease: None,
        };
        // The desktop replaces its native lease on the first poll. Serialize
        // that poll through Ready with other opens and document operations.
        // An abandoned, never-polled subscription owns no graphics resources.
        let opening = Some(Arc::clone(&self.confirmed));
        Ok(stream::unfold(
            (events, subscription, opening),
            |(mut events, mut subscription, opening)| async move {
                let _acquiring = match opening {
                    Some(documents) => {
                        let guard = documents.lock_owned().await;
                        active(&subscription.active).take();
                        Some(guard)
                    }
                    None => None,
                };
                let event = events.next().await?;
                subscription.receive(&event);
                Some((event, (events, subscription, None)))
            },
        )
        .boxed())
    }

    fn target(&self, project: &str, lease: &str) -> Result<Arc<Surface>, ViewportError> {
        active(&self.active)
            .as_ref()
            .filter(|surface| surface.scope.project == project && surface.lease == lease)
            .cloned()
            .ok_or(ViewportError::StaleLease)
    }

    fn check(&self, surface: &Surface) -> Result<(), ViewportError> {
        self.target(&surface.scope.project, &surface.lease)
            .map(drop)
    }

    pub(super) async fn read(
        &self,
        input: ViewportTarget,
    ) -> Result<DocumentSnapshot, ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        let mut cache = self.confirmed.lock().await;
        self.check(&surface)?;

        let result = self
            .projects
            .store()
            .document(&input.project_id, self.projects.now())
            .await;

        if let Ok(document) = &result {
            cache.insert(input.project_id.clone(), document.clone());
        }

        canvas.document = cache.get(&input.project_id).cloned();
        drop(cache);
        self.check(&surface)?;
        canvas.preview = None;
        canvas.draft_rectangle = None;
        canvas.writable = result.is_ok();

        let keeps_selection = canvas.selected.as_deref().is_some_and(|id| {
            canvas
                .document
                .as_ref()
                .is_some_and(|doc| doc.element(id).is_some())
        });
        if !keeps_selection {
            canvas.selected = None;
        }

        if canvas.document.is_some() {
            surface
                .draw(self.graphics.as_ref(), canvas.scene(None))
                .await?;

            if let Some(placement) = canvas.placement {
                surface.place(self.graphics.as_ref(), placement).await?;
            }
        }

        result.map_err(|failure| document_error(failure, &canvas))
    }

    pub(super) async fn place(&self, input: PlaceViewport) -> Result<(), ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        self.check(&surface)?;

        let mut placement = input.placement;
        canvas.placement = Some(placement);
        if canvas.document.is_none() {
            placement.visible = false;
        }

        surface.place(self.graphics.as_ref(), placement).await?;

        if !placement.visible {
            let cleared_preview = canvas.preview.take().is_some();
            let cleared_draft = canvas.draft_rectangle.take().is_some();
            if cleared_preview || cleared_draft {
                // Replace the hidden surface's draft before its next presentation.
                surface
                    .draw(self.graphics.as_ref(), canvas.scene(None))
                    .await?;
            }
        }

        Ok(())
    }

    pub(super) async fn preview(&self, input: SetViewportColor) -> Result<(), ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        self.check(&surface)?;

        let has_element = canvas
            .document
            .as_ref()
            .is_some_and(|document| document.element(&input.element_id).is_some());
        if !canvas.writable || !has_element {
            return Err(ViewportError::StaleRevision);
        }

        surface
            .preview(
                self.graphics.as_ref(),
                &mut canvas,
                ElementPreview {
                    element_id: input.element_id,
                    edit: DocumentEdit::Hue(input.hue),
                },
            )
            .await
    }

    pub(super) async fn preview_geometry(
        &self,
        input: ViewportGeometry,
    ) -> Result<(), ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        self.check(&surface)?;

        let graphics = self.graphics.as_ref();

        surface
            .confirmed_edit(graphics, &mut canvas, &input.element_id, input.revision)
            .await?;
        surface
            .preview(
                graphics,
                &mut canvas,
                ElementPreview {
                    element_id: input.element_id.clone(),
                    edit: DocumentEdit::Geometry(input.geometry()),
                },
            )
            .await
    }

    pub(super) async fn preview_rotation(
        &self,
        input: ViewportRotation,
    ) -> Result<(), ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        self.check(&surface)?;

        let graphics = self.graphics.as_ref();

        surface
            .confirmed_edit(graphics, &mut canvas, &input.element_id, input.revision)
            .await?;
        surface
            .preview(
                graphics,
                &mut canvas,
                ElementPreview {
                    element_id: input.element_id,
                    edit: DocumentEdit::Rotation(input.rotation),
                },
            )
            .await
    }

    pub(super) async fn select(&self, input: SetViewportSelection) -> Result<(), ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        self.check(&surface)?;

        let unknown_element = input.element_id.as_deref().is_some_and(|id| {
            canvas
                .document
                .as_ref()
                .is_none_or(|document| document.element(id).is_none())
        });
        if !canvas.writable || unknown_element {
            return Err(ViewportError::StaleRevision);
        }
        if input.element_id == canvas.selected {
            return Ok(());
        }

        let preview = match (&canvas.preview, &input.element_id) {
            (
                Some(ElementPreview {
                    element_id,
                    edit: DocumentEdit::Geometry(_) | DocumentEdit::Rotation(_),
                }),
                next_selected,
            ) if next_selected.as_deref() != Some(element_id.as_str()) => None,
            (preview, _) => preview.clone(),
        };
        let scene = canvas.scene_with_selection(preview.as_ref(), input.element_id.as_deref());

        surface.draw(self.graphics.as_ref(), scene).await?;
        self.check(&surface)?;
        canvas.preview = preview;
        canvas.selected = input.element_id;
        Ok(())
    }

    pub(super) async fn set_view(&self, input: SetViewportView) -> Result<(), ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        self.check(&surface)?;

        if !canvas.writable {
            return Err(ViewportError::StaleRevision);
        }

        let transform = input.transform();
        let same_origin = canvas.view.origin_x.to_bits() == transform.origin_x.to_bits()
            && canvas.view.origin_y.to_bits() == transform.origin_y.to_bits();
        let same_zoom = canvas.view.zoom.to_bits() == transform.zoom.to_bits();
        if same_origin && same_zoom {
            return Ok(());
        }

        let scene = Canvas::scene_for(
            canvas.document.as_ref(),
            canvas.preview.as_ref(),
            canvas.draft_rectangle,
            canvas.selected.as_deref(),
            transform,
        );
        surface.draw(self.graphics.as_ref(), scene).await?;
        self.check(&surface)?;
        canvas.view = transform;
        Ok(())
    }

    pub(super) async fn set_draft_rectangle(
        &self,
        input: SetViewportDraftRectangle,
    ) -> Result<(), ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        self.check(&surface)?;

        if !canvas.writable {
            return Err(ViewportError::StaleRevision);
        }

        let same_draft = match (canvas.draft_rectangle, input.draft) {
            (None, None) => true,
            (Some(left), Some(right)) => {
                let same_pos =
                    left.x.to_bits() == right.x.to_bits() && left.y.to_bits() == right.y.to_bits();
                let same_size = left.width.to_bits() == right.width.to_bits()
                    && left.height.to_bits() == right.height.to_bits();
                same_pos && same_size && left.hue == right.hue
            }
            _ => false,
        };
        if same_draft {
            return Ok(());
        }

        let scene = Canvas::scene_for(
            canvas.document.as_ref(),
            canvas.preview.as_ref(),
            input.draft,
            canvas.selected.as_deref(),
            canvas.view,
        );
        surface.draw(self.graphics.as_ref(), scene).await?;
        self.check(&surface)?;
        canvas.draft_rectangle = input.draft;
        Ok(())
    }

    pub(super) async fn commit(
        &self,
        project_id: String,
        lease: &str,
        element_id: &str,
        revision: u32,
        edit: DocumentEdit,
    ) -> Result<DocumentSnapshot, ViewportError> {
        let surface = self.target(&project_id, lease)?;
        let mut canvas = surface.canvas.lock().await;
        let mut cache = self.confirmed.lock().await;
        self.check(&surface)?;

        let document = surface
            .confirmed_edit(self.graphics.as_ref(), &mut canvas, element_id, revision)
            .await?
            .clone();

        let preview = ElementPreview {
            element_id: element_id.to_owned(),
            edit,
        };

        // The host checks its lease and that this scene can be presented
        // before the store admits the write.
        surface
            .draw(self.graphics.as_ref(), canvas.scene(Some(&preview)))
            .await?;
        self.check(&surface)?;

        canvas.preview = None;
        canvas.draft_rectangle = None;
        let current = document
            .element(element_id)
            .ok_or(ViewportError::StaleRevision)?;
        let unchanged = match edit {
            DocumentEdit::Geometry(geometry) => current.geometry() == geometry,
            DocumentEdit::Rotation(rotation) => {
                let normalized = if rotation == 0.0 { 0.0 } else { rotation };
                current.rotation.to_bits() == normalized.to_bits()
            }
            DocumentEdit::Hue(_) => false,
        };
        if unchanged {
            return Ok(document);
        }

        let result = self
            .projects
            .store()
            .edit_document(&project_id, &document, element_id, edit)
            .await;

        match result {
            Ok(document) => {
                cache.insert(project_id, document.clone());
                canvas.document = Some(document.clone());
                Ok(document)
            }
            Err(failure) => {
                drop(cache);
                canvas.writable = false;
                surface
                    .draw(self.graphics.as_ref(), canvas.scene(None))
                    .await?;
                Err(document_error(failure, &canvas))
            }
        }
    }

    pub(super) async fn create_element(
        &self,
        input: CreateViewportElement,
    ) -> Result<CreatedElement, ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        let mut cache = self.confirmed.lock().await;
        self.check(&surface)?;

        let document = surface
            .confirmed_document(self.graphics.as_ref(), &mut canvas, input.revision)
            .await?
            .clone();

        if document.elements.len() >= MAX_SHAPES {
            return Err(ViewportError::ElementLimitReached);
        }

        let element_id = input
            .element_id
            .unwrap_or_else(|| Uuid::now_v7().to_string());
        if document.element(&element_id).is_some() {
            return Err(ViewportError::StaleRevision);
        }

        let element = DocumentElement {
            id: element_id.clone(),
            x: input.x,
            y: input.y,
            width: input.width,
            height: input.height,
            rotation: if input.rotation == 0.0 {
                0.0
            } else {
                input.rotation
            },
            hue: input.hue,
        };
        let insert_at = input
            .stacking_position
            .map_or(document.elements.len(), |pos| {
                (pos as usize).min(document.elements.len())
            });

        let mut candidate_elements = document.elements.clone();
        candidate_elements.insert(insert_at, element.clone());
        let candidate = DocumentSnapshot {
            revision: document.revision,
            elements: candidate_elements,
        };
        let scene = Canvas::scene_for(
            Some(&candidate),
            None,
            None,
            canvas.selected.as_deref(),
            canvas.view,
        );

        surface.draw(self.graphics.as_ref(), scene).await?;
        self.check(&surface)?;
        canvas.preview = None;
        canvas.draft_rectangle = None;

        let result = self
            .projects
            .store()
            .create_element(
                &input.project_id,
                &document,
                element,
                Some(insert_at),
                self.projects.now(),
            )
            .await;

        match result {
            Ok(saved) => {
                cache.insert(input.project_id, saved.clone());
                canvas.document = Some(saved.clone());
                Ok(CreatedElement {
                    document: saved,
                    element_id,
                })
            }
            Err(failure) => {
                drop(cache);
                canvas.writable = false;
                surface
                    .draw(self.graphics.as_ref(), canvas.scene(None))
                    .await?;
                Err(document_error(failure, &canvas))
            }
        }
    }

    pub(super) async fn delete_elements(
        &self,
        input: DeleteViewportElements,
    ) -> Result<DocumentSnapshot, ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        let mut cache = self.confirmed.lock().await;
        self.check(&surface)?;

        let document = surface
            .confirmed_document(self.graphics.as_ref(), &mut canvas, input.revision)
            .await?
            .clone();

        let targets: HashSet<&str> = input.element_ids.iter().map(String::as_str).collect();
        let all_present = input
            .element_ids
            .iter()
            .all(|id| document.element(id).is_some());
        if !all_present {
            canvas.preview = None;
            canvas.writable = false;
            surface
                .draw(self.graphics.as_ref(), canvas.scene(None))
                .await?;
            return Err(ViewportError::StaleRevision);
        }

        let remaining: Vec<DocumentElement> = document
            .elements
            .iter()
            .filter(|element| !targets.contains(element.id.as_str()))
            .cloned()
            .collect();
        let candidate = DocumentSnapshot {
            revision: document.revision,
            elements: remaining,
        };
        let next_selected = canvas
            .selected
            .as_deref()
            .filter(|id| !targets.contains(*id));
        let clear_selection = next_selected.is_none();
        let scene = Canvas::scene_for(Some(&candidate), None, None, next_selected, canvas.view);

        surface.draw(self.graphics.as_ref(), scene).await?;
        self.check(&surface)?;
        canvas.preview = None;
        canvas.draft_rectangle = None;

        let result = self
            .projects
            .store()
            .delete_elements(&input.project_id, &document, &input.element_ids)
            .await;

        match result {
            Ok(saved) => {
                cache.insert(input.project_id, saved.clone());
                canvas.document = Some(saved.clone());
                if clear_selection {
                    canvas.selected = None;
                }
                Ok(saved)
            }
            Err(failure) => {
                drop(cache);
                canvas.writable = false;
                surface
                    .draw(self.graphics.as_ref(), canvas.scene(None))
                    .await?;
                Err(document_error(failure, &canvas))
            }
        }
    }

    pub(super) async fn reorder_elements(
        &self,
        input: ReorderViewportElements,
    ) -> Result<DocumentSnapshot, ViewportError> {
        let surface = self.target(&input.project_id, &input.lease)?;
        let mut canvas = surface.canvas.lock().await;
        let mut cache = self.confirmed.lock().await;
        self.check(&surface)?;

        let document = surface
            .confirmed_document(self.graphics.as_ref(), &mut canvas, input.revision)
            .await?
            .clone();

        let same_len = input.order.len() == document.elements.len();
        let mut reordered = Vec::with_capacity(input.order.len());
        let mut valid_permutation = same_len;
        if valid_permutation {
            for id in &input.order {
                if let Some(element) = document.element(id) {
                    reordered.push(element.clone());
                } else {
                    valid_permutation = false;
                    break;
                }
            }
        }
        if !valid_permutation {
            canvas.preview = None;
            canvas.draft_rectangle = None;
            canvas.writable = false;
            surface
                .draw(self.graphics.as_ref(), canvas.scene(None))
                .await?;
            return Err(ViewportError::StaleRevision);
        }

        let unchanged = document
            .elements
            .iter()
            .zip(&input.order)
            .all(|(element, id)| element.id == *id);
        if unchanged {
            canvas.preview = None;
            canvas.draft_rectangle = None;
            return Ok(document);
        }

        let candidate = DocumentSnapshot {
            revision: document.revision,
            elements: reordered,
        };
        let scene = Canvas::scene_for(
            Some(&candidate),
            None,
            None,
            canvas.selected.as_deref(),
            canvas.view,
        );

        surface.draw(self.graphics.as_ref(), scene).await?;
        self.check(&surface)?;
        canvas.preview = None;
        canvas.draft_rectangle = None;

        let result = self
            .projects
            .store()
            .reorder_elements(&input.project_id, &document, &input.order)
            .await;

        match result {
            Ok(saved) => {
                cache.insert(input.project_id, saved.clone());
                canvas.document = Some(saved.clone());
                Ok(saved)
            }
            Err(failure) => {
                drop(cache);
                canvas.writable = false;
                surface
                    .draw(self.graphics.as_ref(), canvas.scene(None))
                    .await?;
                Err(document_error(failure, &canvas))
            }
        }
    }
}

fn document_error(failure: DocumentFailure, canvas: &Canvas) -> ViewportError {
    match failure {
        DocumentFailure::ProjectMissing => ViewportError::ProjectMissing,
        DocumentFailure::StaleRevision => ViewportError::StaleRevision,
        DocumentFailure::ElementLimitReached => ViewportError::ElementLimitReached,
        DocumentFailure::StorageFailed => ViewportError::StorageFailed {
            confirmed: canvas.document.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use mannie_plugin_sdk::services::graphics::{
        DOCUMENT_LIMIT, GraphicsOverlay, GraphicsShape, GraphicsTransform,
    };

    use super::{
        Canvas, HANDLE_FILL, HANDLE_SIZE_CSS_PIXELS, HANDLE_STROKE, OUTLINE,
        ROTATION_HANDLE_OFFSET_CSS_PIXELS, ROTATION_HANDLE_SIZE_CSS_PIXELS, ViewportError,
        validated_scene,
    };
    use crate::document::{DocumentElement, DocumentSnapshot};

    #[test]
    fn shape_and_outline_keep_the_same_document_edges_outside_the_viewport() {
        let element = DocumentElement {
            x: -20.0,
            y: 75.0,
            width: 70.0,
            height: 80.0,
            ..DocumentElement::seed()
        };
        let selected = element.id.clone();
        let canvas = Canvas {
            document: Some(DocumentSnapshot {
                revision: 1,
                elements: vec![element],
            }),
            ..Canvas::default()
        };

        let scene = validated_scene(canvas.scene_with_selection(None, Some(&selected))).unwrap();
        assert_eq!(scene.view, GraphicsTransform::IDENTITY);
        let [GraphicsShape::Rectangle(fill)] = scene.shapes.as_slice() else {
            panic!("expected one rectangle");
        };
        let [
            GraphicsOverlay::RectangleOutline(outline),
            GraphicsOverlay::Line(stem),
            GraphicsOverlay::Handle(nw),
            GraphicsOverlay::Handle(ne),
            GraphicsOverlay::Handle(se),
            GraphicsOverlay::Handle(sw),
            GraphicsOverlay::Handle(rotate),
        ] = scene.overlays.as_slice()
        else {
            panic!("expected one rectangle outline, stem, four corner handles and rotation handle");
        };

        for rect in [fill, outline] {
            assert_eq!(
                [rect.x, rect.y, rect.width, rect.height],
                [-20.0, 75.0, 70.0, 80.0]
            );
        }
        assert_eq!(outline.color, OUTLINE);
        assert_eq!(
            [stem.x1, stem.y1, stem.x2, stem.y2],
            [15.0, 75.0, 15.0, 75.0]
        );
        assert_eq!(
            [
                stem.offset_x1.to_bits(),
                stem.offset_y1.to_bits(),
                stem.offset_x2.to_bits(),
                stem.offset_y2.to_bits(),
            ],
            [
                0.0_f64.to_bits(),
                0.0_f64.to_bits(),
                0.0_f64.to_bits(),
                (-ROTATION_HANDLE_OFFSET_CSS_PIXELS).to_bits(),
            ]
        );

        for (handle, x, y) in [
            (nw, -20.0, 75.0),
            (ne, 50.0, 75.0),
            (se, 50.0, 155.0),
            (sw, -20.0, 155.0),
        ] {
            assert_eq!(
                [handle.x, handle.y, handle.size],
                [x, y, HANDLE_SIZE_CSS_PIXELS]
            );
            assert_eq!(handle.fill, HANDLE_FILL);
            assert_eq!(handle.stroke, HANDLE_STROKE);
        }
        assert_eq!(
            [
                rotate.x.to_bits(),
                rotate.y.to_bits(),
                rotate.size.to_bits(),
                rotate.offset_x.to_bits(),
                rotate.offset_y.to_bits(),
            ],
            [
                15.0_f64.to_bits(),
                75.0_f64.to_bits(),
                ROTATION_HANDLE_SIZE_CSS_PIXELS.to_bits(),
                0.0_f64.to_bits(),
                (-ROTATION_HANDLE_OFFSET_CSS_PIXELS).to_bits(),
            ]
        );
        assert!(rotate.round);

        let mut invalid = scene;
        let GraphicsShape::Rectangle(rect) = &mut invalid.shapes[0];
        rect.width = f64::INFINITY;
        assert!(matches!(
            validated_scene(invalid),
            Err(ViewportError::RenderFailed)
        ));
    }

    #[test]
    fn selection_overlays_stay_valid_at_full_document_limits() {
        let max_element = DocumentElement {
            x: -DOCUMENT_LIMIT,
            y: -DOCUMENT_LIMIT,
            width: DOCUMENT_LIMIT * 2.0,
            height: DOCUMENT_LIMIT * 2.0,
            ..DocumentElement::seed()
        };
        let max_selected = max_element.id.clone();
        let max_canvas = Canvas {
            document: Some(DocumentSnapshot {
                revision: 1,
                elements: vec![max_element],
            }),
            ..Canvas::default()
        };
        let max_scene =
            validated_scene(max_canvas.scene_with_selection(None, Some(&max_selected))).unwrap();
        assert_eq!(max_scene.overlays.len(), 7);
    }

    #[test]
    fn paints_multiple_elements_in_stacking_order_with_selection_overlays_above_all_shapes() {
        let first = DocumentElement {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 80.0,
            hue: 0,
            ..DocumentElement::seed()
        };
        let second = DocumentElement {
            x: 34.0,
            y: 44.0,
            width: 120.0,
            height: 90.0,
            hue: 240,
            ..DocumentElement::seed()
        };
        let selected = second.id.clone();
        let canvas = Canvas {
            document: Some(DocumentSnapshot {
                revision: 2,
                elements: vec![first, second],
            }),
            ..Canvas::default()
        };

        let scene = validated_scene(canvas.scene_with_selection(None, Some(&selected))).unwrap();
        assert_eq!(scene.shapes.len(), 2);
        let [
            GraphicsShape::Rectangle(bottom),
            GraphicsShape::Rectangle(top),
        ] = scene.shapes.as_slice()
        else {
            panic!("expected two rectangles in stacking order");
        };
        assert_eq!([bottom.x, bottom.y], [10.0, 20.0]);
        assert_eq!([top.x, top.y], [34.0, 44.0]);
        assert_eq!(scene.overlays.len(), 7);
    }
}
