//! The project's native viewport, its generated commands and the scene that
//! Designer draws. The desktop hosts the graphics surface for this view.

use std::collections::HashSet;
use std::sync::Arc;

use mannie_plugin_sdk::ipc::{
    ChannelSpec, CommandSpec, Handlers, InputRefusal, Interface, PluginError, Validate,
};
use mannie_plugin_sdk::services::graphics::{
    DOCUMENT_LIMIT, GraphicsApi, GraphicsError, GraphicsEvent, GraphicsPlacement,
    GraphicsTransform, MAX_SHAPES, MAX_ZOOM, MIN_ZOOM,
};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::document::{
    CreatedElement, CreatedElements, DocumentEdit, DocumentSnapshot, ElementTransform,
    RectangleGeometry, valid_fill, valid_rotation,
};
use crate::plugin::Projects;

mod session;
use session::Viewports;

fn validate_project(project: &str) -> Result<(), InputRefusal> {
    uuid::Uuid::try_parse(project)
        .map(|_| ())
        .map_err(|_error| InputRefusal::new("projectId"))
}

fn validate_target(project: &str, lease: &str) -> Result<(), InputRefusal> {
    validate_project(project)?;
    let bad_length = lease.is_empty() || lease.len() > 128;
    let has_control = lease.chars().any(char::is_control);
    if bad_length || has_control {
        return Err(InputRefusal::new("lease"));
    }

    Ok(())
}

fn validate_element_id(element_id: &str) -> Result<(), InputRefusal> {
    uuid::Uuid::try_parse(element_id)
        .map(|_| ())
        .map_err(|_error| InputRefusal::new("elementId"))
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OpenViewport {
    project_id: String,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ViewportTarget {
    project_id: String,
    lease: String,
}

impl Validate for ViewportTarget {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)
    }
}

impl Validate for OpenViewport {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_project(&self.project_id)
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlaceViewport {
    project_id: String,
    lease: String,
    placement: GraphicsPlacement,
}

impl Validate for PlaceViewport {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        if !self.placement.valid() {
            return Err(InputRefusal::new("placement"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetViewportColor {
    project_id: String,
    lease: String,
    element_id: String,
    fill: String,
}

impl Validate for SetViewportColor {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        validate_element_id(&self.element_id)?;
        if !valid_fill(&self.fill) {
            return Err(InputRefusal::new("fill"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetViewportSelection {
    project_id: String,
    lease: String,
    element_ids: Vec<String>,
}

impl Validate for SetViewportSelection {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        if self.element_ids.len() > MAX_SHAPES {
            return Err(InputRefusal::new("elementIds"));
        }

        let mut seen = HashSet::with_capacity(self.element_ids.len());
        for id in &self.element_ids {
            validate_element_id(id).map_err(|_refusal| InputRefusal::new("elementIds"))?;
            if !seen.insert(id.as_str()) {
                return Err(InputRefusal::new("elementIds"));
            }
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CommitViewportColor {
    project_id: String,
    lease: String,
    element_id: String,
    revision: u32,
    fill: String,
}

impl Validate for CommitViewportColor {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        validate_element_id(&self.element_id)?;

        if !valid_fill(&self.fill) {
            return Err(InputRefusal::new("fill"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ViewportGeometry {
    project_id: String,
    lease: String,
    element_id: String,
    revision: u32,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl ViewportGeometry {
    fn geometry(&self) -> RectangleGeometry {
        RectangleGeometry {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

impl Validate for ViewportGeometry {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        validate_element_id(&self.element_id)?;

        if !self.geometry().valid() {
            return Err(InputRefusal::new("geometry"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ViewportRotation {
    project_id: String,
    lease: String,
    element_id: String,
    revision: u32,
    rotation: f64,
}

impl Validate for ViewportRotation {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        validate_element_id(&self.element_id)?;

        if !valid_rotation(self.rotation) {
            return Err(InputRefusal::new("rotation"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetViewportTransforms {
    project_id: String,
    lease: String,
    revision: u32,
    transforms: Vec<ElementTransform>,
}

impl Validate for SetViewportTransforms {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        validate_transform_list(&self.transforms, true)
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CommitViewportTransforms {
    project_id: String,
    lease: String,
    revision: u32,
    transforms: Vec<ElementTransform>,
}

impl Validate for CommitViewportTransforms {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        validate_transform_list(&self.transforms, false)
    }
}

fn validate_transform_list(
    transforms: &[ElementTransform],
    allow_empty: bool,
) -> Result<(), InputRefusal> {
    let invalid_count = (!allow_empty && transforms.is_empty()) || transforms.len() > MAX_SHAPES;
    if invalid_count {
        return Err(InputRefusal::new("transforms"));
    }

    let mut seen = HashSet::with_capacity(transforms.len());
    for transform in transforms {
        if !transform.valid() || !seen.insert(transform.element_id.as_str()) {
            return Err(InputRefusal::new("transforms"));
        }
    }

    Ok(())
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateViewportElement {
    project_id: String,
    lease: String,
    revision: u32,
    element_id: Option<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    rotation: f64,
    fill: String,
    stacking_position: Option<u32>,
}

impl CreateViewportElement {
    fn geometry(&self) -> RectangleGeometry {
        RectangleGeometry {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

impl Validate for CreateViewportElement {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        if let Some(id) = &self.element_id {
            validate_element_id(id)?;
        }
        if !self.geometry().valid() {
            return Err(InputRefusal::new("geometry"));
        }
        if !valid_rotation(self.rotation) {
            return Err(InputRefusal::new("rotation"));
        }
        if !valid_fill(&self.fill) {
            return Err(InputRefusal::new("fill"));
        }
        if let Some(position) = self.stacking_position
            && usize::try_from(position).is_err_and(|_| true)
        {
            return Err(InputRefusal::new("stackingPosition"));
        }
        if let Some(position) = self.stacking_position
            && (position as usize) > MAX_SHAPES
        {
            return Err(InputRefusal::new("stackingPosition"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewViewportElement {
    element_id: Option<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    rotation: f64,
    fill: String,
    stacking_position: Option<u32>,
}

impl NewViewportElement {
    fn geometry(&self) -> RectangleGeometry {
        RectangleGeometry {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    fn validate_item(&self) -> Result<(), InputRefusal> {
        if let Some(id) = &self.element_id {
            validate_element_id(id).map_err(|_refusal| InputRefusal::new("elements"))?;
        }
        if !self.geometry().valid() {
            return Err(InputRefusal::new("elements"));
        }
        if !valid_rotation(self.rotation) {
            return Err(InputRefusal::new("elements"));
        }
        if !valid_fill(&self.fill) {
            return Err(InputRefusal::new("elements"));
        }
        if let Some(position) = self.stacking_position
            && (position as usize) > MAX_SHAPES
        {
            return Err(InputRefusal::new("elements"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateViewportElements {
    project_id: String,
    lease: String,
    revision: u32,
    elements: Vec<NewViewportElement>,
}

impl Validate for CreateViewportElements {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;

        let invalid_count = self.elements.is_empty() || self.elements.len() > MAX_SHAPES;
        if invalid_count {
            return Err(InputRefusal::new("elements"));
        }

        let mut seen = HashSet::with_capacity(self.elements.len());
        for item in &self.elements {
            item.validate_item()?;
            if let Some(id) = &item.element_id
                && !seen.insert(id.as_str())
            {
                return Err(InputRefusal::new("elements"));
            }
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DeleteViewportElements {
    project_id: String,
    lease: String,
    revision: u32,
    element_ids: Vec<String>,
}

impl Validate for DeleteViewportElements {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;

        let invalid_count = self.element_ids.is_empty() || self.element_ids.len() > MAX_SHAPES;
        if invalid_count {
            return Err(InputRefusal::new("elementIds"));
        }

        let mut seen = HashSet::with_capacity(self.element_ids.len());
        for id in &self.element_ids {
            validate_element_id(id).map_err(|_refusal| InputRefusal::new("elementIds"))?;
            if !seen.insert(id.as_str()) {
                return Err(InputRefusal::new("elementIds"));
            }
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReorderViewportElements {
    project_id: String,
    lease: String,
    revision: u32,
    order: Vec<String>,
}

impl Validate for ReorderViewportElements {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;

        let invalid_count = self.order.is_empty() || self.order.len() > MAX_SHAPES;
        if invalid_count {
            return Err(InputRefusal::new("order"));
        }

        let mut seen = HashSet::with_capacity(self.order.len());
        for id in &self.order {
            validate_element_id(id).map_err(|_refusal| InputRefusal::new("order"))?;
            if !seen.insert(id.as_str()) {
                return Err(InputRefusal::new("order"));
            }
        }

        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DraftRectangle {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    fill: String,
}

impl DraftRectangle {
    fn geometry(&self) -> RectangleGeometry {
        RectangleGeometry {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetViewportDraftRectangle {
    project_id: String,
    lease: String,
    draft: Option<DraftRectangle>,
}

impl Validate for SetViewportDraftRectangle {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        if let Some(draft) = &self.draft {
            if !draft.geometry().valid() {
                return Err(InputRefusal::new("draft"));
            }
            if !valid_fill(&draft.fill) {
                return Err(InputRefusal::new("draft"));
            }
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MarqueeRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl MarqueeRect {
    fn valid(self) -> bool {
        let bounds = -DOCUMENT_LIMIT..=DOCUMENT_LIMIT;
        let positive_size = self.width > 0.0 && self.height > 0.0;
        let edges_fit = [self.x, self.y, self.x + self.width, self.y + self.height]
            .into_iter()
            .all(|edge| bounds.contains(&edge));
        positive_size && edges_fit
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetViewportMarquee {
    project_id: String,
    lease: String,
    marquee: Option<MarqueeRect>,
}

impl Validate for SetViewportMarquee {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        if let Some(marquee) = self.marquee
            && !marquee.valid()
        {
            return Err(InputRefusal::new("marquee"));
        }

        Ok(())
    }
}

const MAX_GUIDES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GuideLine {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl GuideLine {
    fn valid(self) -> bool {
        let bounds = -DOCUMENT_LIMIT..=DOCUMENT_LIMIT;
        [self.x1, self.y1, self.x2, self.y2]
            .into_iter()
            .all(|coord| bounds.contains(&coord))
    }

    fn same(self, other: Self) -> bool {
        let same_start =
            self.x1.to_bits() == other.x1.to_bits() && self.y1.to_bits() == other.y1.to_bits();
        let same_end =
            self.x2.to_bits() == other.x2.to_bits() && self.y2.to_bits() == other.y2.to_bits();
        same_start && same_end
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetViewportGuides {
    project_id: String,
    lease: String,
    guides: Vec<GuideLine>,
}

impl Validate for SetViewportGuides {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        let invalid_count = self.guides.len() > MAX_GUIDES;
        let invalid_line = self.guides.iter().any(|guide| !guide.valid());
        if invalid_count || invalid_line {
            return Err(InputRefusal::new("guides"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetViewportView {
    project_id: String,
    lease: String,
    origin_x: f64,
    origin_y: f64,
    zoom: f64,
}

impl SetViewportView {
    fn transform(&self) -> GraphicsTransform {
        GraphicsTransform::new(self.origin_x, self.origin_y, self.zoom)
    }
}

impl Validate for SetViewportView {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;

        let bounds = -DOCUMENT_LIMIT..=DOCUMENT_LIMIT;
        let origins_fit = bounds.contains(&self.origin_x) && bounds.contains(&self.origin_y);
        let zoom_fits = (MIN_ZOOM..=MAX_ZOOM).contains(&self.zoom);

        if !(origins_fit && zoom_fits) {
            return Err(InputRefusal::new("view"));
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, thiserror::Error)]
#[serde(tag = "code", rename_all = "snake_case")]
enum ViewportError {
    #[error("the project could not be found")]
    ProjectMissing,
    #[error("this platform has no native viewport")]
    UnsupportedPlatform,
    #[error("the graphics context could not be opened")]
    GraphicsUnavailable,
    #[error("the graphics frame could not be presented")]
    RenderFailed,
    #[error("the placement is invalid")]
    InvalidPlacement,
    #[error("the viewport lease is no longer valid")]
    StaleLease,
    #[error("the saved document changed")]
    StaleRevision,
    #[error("the drawing has reached the element limit")]
    ElementLimitReached,
    #[error("the document could not be read or saved")]
    StorageFailed { confirmed: Option<DocumentSnapshot> },
}

impl From<GraphicsError> for ViewportError {
    fn from(error: GraphicsError) -> Self {
        match error {
            GraphicsError::UnsupportedPlatform => Self::UnsupportedPlatform,
            GraphicsError::GraphicsUnavailable => Self::GraphicsUnavailable,
            GraphicsError::RenderFailed => Self::RenderFailed,
            GraphicsError::InvalidPlacement => Self::InvalidPlacement,
            GraphicsError::StaleLease => Self::StaleLease,
        }
    }
}

impl PluginError for ViewportError {
    fn code(&self) -> &'static str {
        match self {
            Self::ProjectMissing => "designer.project_missing",
            Self::UnsupportedPlatform => "designer.unsupported_platform",
            Self::GraphicsUnavailable => "designer.graphics_unavailable",
            Self::RenderFailed => "designer.render_failed",
            Self::InvalidPlacement => "designer.invalid_placement",
            Self::StaleLease => "designer.stale_lease",
            Self::StaleRevision => "designer.stale_revision",
            Self::ElementLimitReached => "designer.element_limit_reached",
            Self::StorageFailed { .. } => "designer.storage_failed",
        }
    }
}

struct FollowViewportChannel;

impl ChannelSpec for FollowViewportChannel {
    const NAME: &'static str = "follow_viewport";
    const DOCS: &'static str = "Opens the project's native viewport until the channel closes.";
    type Input = OpenViewport;
    type Item = GraphicsEvent;
    type Error = ViewportError;
}

struct PlaceViewportCommand;

impl CommandSpec for PlaceViewportCommand {
    const NAME: &'static str = "place_viewport";
    const DOCS: &'static str = "Places or hides the current viewport.";
    type Input = PlaceViewport;
    type Output = ();
    type Error = ViewportError;
}

struct SetViewportColorCommand;

impl CommandSpec for SetViewportColorCommand {
    const NAME: &'static str = "set_viewport_color";
    const DOCS: &'static str = "Previews one rectangle's sRGB fill on the current viewport.";
    type Input = SetViewportColor;
    type Output = ();
    type Error = ViewportError;
}

struct SetViewportSelectionCommand;

impl CommandSpec for SetViewportSelectionCommand {
    const NAME: &'static str = "set_viewport_selection";
    const DOCS: &'static str = "Selects an element or clears the selection on this viewport lease.";
    type Input = SetViewportSelection;
    type Output = ();
    type Error = ViewportError;
}

struct ReadViewportDocumentCommand;

impl CommandSpec for ReadViewportDocumentCommand {
    const NAME: &'static str = "read_viewport_document";
    const DOCS: &'static str = "Reads or initializes the current viewport's saved drawing.";
    type Input = ViewportTarget;
    type Output = DocumentSnapshot;
    type Error = ViewportError;
}

struct CommitViewportColorCommand;

impl CommandSpec for CommitViewportColorCommand {
    const NAME: &'static str = "commit_viewport_color";
    const DOCS: &'static str =
        "Saves one completed fill edit against its confirmed document revision.";
    type Input = CommitViewportColor;
    type Output = DocumentSnapshot;
    type Error = ViewportError;
}

struct SetViewportGeometryCommand;

impl CommandSpec for SetViewportGeometryCommand {
    const NAME: &'static str = "set_viewport_geometry";
    const DOCS: &'static str = "Previews rectangle geometry against its confirmed revision.";
    type Input = ViewportGeometry;
    type Output = ();
    type Error = ViewportError;
}

struct CommitViewportGeometryCommand;

impl CommandSpec for CommitViewportGeometryCommand {
    const NAME: &'static str = "commit_viewport_geometry";
    const DOCS: &'static str = "Saves one completed geometry edit against its confirmed revision.";
    type Input = ViewportGeometry;
    type Output = DocumentSnapshot;
    type Error = ViewportError;
}

struct SetViewportRotationCommand;

impl CommandSpec for SetViewportRotationCommand {
    const NAME: &'static str = "set_viewport_rotation";
    const DOCS: &'static str = "Previews rectangle rotation against its confirmed revision.";
    type Input = ViewportRotation;
    type Output = ();
    type Error = ViewportError;
}

struct CommitViewportRotationCommand;

impl CommandSpec for CommitViewportRotationCommand {
    const NAME: &'static str = "commit_viewport_rotation";
    const DOCS: &'static str = "Saves one completed rotation edit against its confirmed revision.";
    type Input = ViewportRotation;
    type Output = DocumentSnapshot;
    type Error = ViewportError;
}

struct SetViewportTransformsCommand;

impl CommandSpec for SetViewportTransformsCommand {
    const NAME: &'static str = "set_viewport_transforms";
    const DOCS: &'static str = "Previews geometry and rotation edits for multiple elements against the confirmed revision.";
    type Input = SetViewportTransforms;
    type Output = ();
    type Error = ViewportError;
}

struct CommitViewportTransformsCommand;

impl CommandSpec for CommitViewportTransformsCommand {
    const NAME: &'static str = "commit_viewport_transforms";
    const DOCS: &'static str =
        "Saves geometry and rotation edits for multiple elements in one atomic transaction.";
    type Input = CommitViewportTransforms;
    type Output = DocumentSnapshot;
    type Error = ViewportError;
}

struct SetViewportViewCommand;

impl CommandSpec for SetViewportViewCommand {
    const NAME: &'static str = "set_viewport_view";
    const DOCS: &'static str = "Sets the camera origin and zoom for the active viewport lease.";
    type Input = SetViewportView;
    type Output = ();
    type Error = ViewportError;
}

struct CreateViewportElementCommand;

impl CommandSpec for CreateViewportElementCommand {
    const NAME: &'static str = "create_viewport_element";
    const DOCS: &'static str =
        "Creates and persists one rectangle element against its confirmed document revision.";
    type Input = CreateViewportElement;
    type Output = CreatedElement;
    type Error = ViewportError;
}

struct CreateViewportElementsCommand;

impl CommandSpec for CreateViewportElementsCommand {
    const NAME: &'static str = "create_viewport_elements";
    const DOCS: &'static str =
        "Creates or restores one or more rectangle elements in one transaction.";
    type Input = CreateViewportElements;
    type Output = CreatedElements;
    type Error = ViewportError;
}

struct DeleteViewportElementsCommand;

impl CommandSpec for DeleteViewportElementsCommand {
    const NAME: &'static str = "delete_viewport_elements";
    const DOCS: &'static str =
        "Erases one or more elements against their confirmed document revision.";
    type Input = DeleteViewportElements;
    type Output = DocumentSnapshot;
    type Error = ViewportError;
}

struct SetViewportDraftRectangleCommand;

impl CommandSpec for SetViewportDraftRectangleCommand {
    const NAME: &'static str = "set_viewport_draft_rectangle";
    const DOCS: &'static str = "Previews or clears a live dragged rectangle above existing shapes.";
    type Input = SetViewportDraftRectangle;
    type Output = ();
    type Error = ViewportError;
}

struct SetViewportMarqueeCommand;

impl CommandSpec for SetViewportMarqueeCommand {
    const NAME: &'static str = "set_viewport_marquee";
    const DOCS: &'static str =
        "Previews or clears a live selection marquee overlay on the viewport.";
    type Input = SetViewportMarquee;
    type Output = ();
    type Error = ViewportError;
}

struct SetViewportGuidesCommand;

impl CommandSpec for SetViewportGuidesCommand {
    const NAME: &'static str = "set_viewport_guides";
    const DOCS: &'static str = "Previews or clears transient snapping guide lines on the viewport.";
    type Input = SetViewportGuides;
    type Output = ();
    type Error = ViewportError;
}

struct ReorderViewportElementsCommand;

impl CommandSpec for ReorderViewportElementsCommand {
    const NAME: &'static str = "reorder_viewport_elements";
    const DOCS: &'static str =
        "Reorders all elements in stacking order against their confirmed document revision.";
    type Input = ReorderViewportElements;
    type Output = DocumentSnapshot;
    type Error = ViewportError;
}

pub(crate) fn interface(base: Interface) -> Interface {
    base.channel::<FollowViewportChannel>()
        .command::<PlaceViewportCommand>()
        .command::<SetViewportColorCommand>()
        .command::<ReadViewportDocumentCommand>()
        .command::<CommitViewportColorCommand>()
        .command::<SetViewportSelectionCommand>()
        .command::<SetViewportGeometryCommand>()
        .command::<CommitViewportGeometryCommand>()
        .command::<SetViewportRotationCommand>()
        .command::<CommitViewportRotationCommand>()
        .command::<SetViewportTransformsCommand>()
        .command::<CommitViewportTransformsCommand>()
        .command::<SetViewportViewCommand>()
        .command::<CreateViewportElementCommand>()
        .command::<CreateViewportElementsCommand>()
        .command::<DeleteViewportElementsCommand>()
        .command::<SetViewportDraftRectangleCommand>()
        .command::<SetViewportMarqueeCommand>()
        .command::<SetViewportGuidesCommand>()
        .command::<ReorderViewportElementsCommand>()
}

fn register_overlay_handlers(base: Handlers, viewports: &Arc<Viewports>) -> Handlers {
    let drafting = Arc::clone(viewports);
    let marqueeing = Arc::clone(viewports);
    let guiding = Arc::clone(viewports);
    let reordering = Arc::clone(viewports);

    base.command::<SetViewportDraftRectangleCommand, _, _>(move |input| {
        let viewports = Arc::clone(&drafting);
        async move { viewports.set_draft_rectangle(input).await }
    })
    .command::<SetViewportMarqueeCommand, _, _>(move |input| {
        let viewports = Arc::clone(&marqueeing);
        async move { viewports.set_marquee(input).await }
    })
    .command::<SetViewportGuidesCommand, _, _>(move |input| {
        let viewports = Arc::clone(&guiding);
        async move { viewports.set_guides(input).await }
    })
    .command::<ReorderViewportElementsCommand, _, _>(move |input| {
        let viewports = Arc::clone(&reordering);
        async move { viewports.reorder_elements(input).await }
    })
}

fn register_edit_handlers(base: Handlers, viewports: &Arc<Viewports>) -> Handlers {
    let previewing_geometry = Arc::clone(viewports);
    let saving_geometry = Arc::clone(viewports);
    let previewing_rotation = Arc::clone(viewports);
    let saving_rotation = Arc::clone(viewports);
    let previewing_transforms = Arc::clone(viewports);
    let saving_transforms = Arc::clone(viewports);
    let saving_color = Arc::clone(viewports);
    let creating = Arc::clone(viewports);
    let creating_many = Arc::clone(viewports);
    let deleting = Arc::clone(viewports);

    let base = base
        .command::<CommitViewportColorCommand, _, _>(move |input| {
            let viewports = Arc::clone(&saving_color);
            async move {
                viewports
                    .commit(
                        input.project_id,
                        &input.lease,
                        &input.element_id,
                        input.revision,
                        DocumentEdit::Fill(input.fill),
                    )
                    .await
            }
        })
        .command::<SetViewportGeometryCommand, _, _>(move |input| {
            let viewports = Arc::clone(&previewing_geometry);
            async move { viewports.preview_geometry(input).await }
        })
        .command::<CommitViewportGeometryCommand, _, _>(move |input| {
            let viewports = Arc::clone(&saving_geometry);
            async move {
                let edit = DocumentEdit::Geometry(input.geometry());

                viewports
                    .commit(
                        input.project_id,
                        &input.lease,
                        &input.element_id,
                        input.revision,
                        edit,
                    )
                    .await
            }
        })
        .command::<SetViewportRotationCommand, _, _>(move |input| {
            let viewports = Arc::clone(&previewing_rotation);
            async move { viewports.preview_rotation(input).await }
        })
        .command::<CommitViewportRotationCommand, _, _>(move |input| {
            let viewports = Arc::clone(&saving_rotation);
            async move {
                viewports
                    .commit(
                        input.project_id,
                        &input.lease,
                        &input.element_id,
                        input.revision,
                        DocumentEdit::Rotation(input.rotation),
                    )
                    .await
            }
        })
        .command::<SetViewportTransformsCommand, _, _>(move |input| {
            let viewports = Arc::clone(&previewing_transforms);
            async move { viewports.preview_transforms(input).await }
        })
        .command::<CommitViewportTransformsCommand, _, _>(move |input| {
            let viewports = Arc::clone(&saving_transforms);
            async move { viewports.commit_transforms(input).await }
        })
        .command::<CreateViewportElementCommand, _, _>(move |input| {
            let viewports = Arc::clone(&creating);
            async move { viewports.create_element(input).await }
        })
        .command::<CreateViewportElementsCommand, _, _>(move |input| {
            let viewports = Arc::clone(&creating_many);
            async move { viewports.create_elements(input).await }
        })
        .command::<DeleteViewportElementsCommand, _, _>(move |input| {
            let viewports = Arc::clone(&deleting);
            async move { viewports.delete_elements(input).await }
        });

    register_overlay_handlers(base, viewports)
}

pub(crate) fn handlers(
    base: Handlers,
    projects: Arc<Projects>,
    graphics: Arc<dyn GraphicsApi>,
) -> Handlers {
    let viewports = Arc::new(Viewports::new(projects, graphics));
    let opening = Arc::clone(&viewports);
    let reading = Arc::clone(&viewports);
    let placing = Arc::clone(&viewports);
    let drawing = Arc::clone(&viewports);
    let selecting = Arc::clone(&viewports);
    let viewing = Arc::clone(&viewports);
    let base = base
        .channel::<FollowViewportChannel, _, _>(move |input| {
            let viewports = Arc::clone(&opening);
            async move { viewports.open(input.project_id).await }
        })
        .command::<ReadViewportDocumentCommand, _, _>(move |input| {
            let viewports = Arc::clone(&reading);
            async move { viewports.read(input).await }
        })
        .command::<PlaceViewportCommand, _, _>(move |input| {
            let viewports = Arc::clone(&placing);
            async move { viewports.place(input).await }
        })
        .command::<SetViewportColorCommand, _, _>(move |input| {
            let viewports = Arc::clone(&drawing);
            async move { viewports.preview(input).await }
        })
        .command::<SetViewportSelectionCommand, _, _>(move |input| {
            let viewports = Arc::clone(&selecting);
            async move { viewports.select(input).await }
        })
        .command::<SetViewportViewCommand, _, _>(move |input| {
            let viewports = Arc::clone(&viewing);
            async move { viewports.set_view(input).await }
        });

    register_edit_handlers(base, &viewports)
}
