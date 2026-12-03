//! The project's native viewport, its generated commands and the scene that
//! Designer draws. The desktop hosts the graphics surface for this view.

use std::sync::Arc;

use mannie_plugin_sdk::ipc::{
    ChannelSpec, CommandSpec, Handlers, InputRefusal, Interface, PluginError, Validate,
};
use mannie_plugin_sdk::services::graphics::{
    DOCUMENT_LIMIT, GraphicsApi, GraphicsError, GraphicsEvent, GraphicsPlacement,
    GraphicsTransform, MAX_ZOOM, MIN_ZOOM,
};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::document::{DocumentEdit, DocumentSnapshot, RectangleGeometry, valid_rotation};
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
    if lease.is_empty() || lease.len() > 128 || lease.chars().any(char::is_control) {
        return Err(InputRefusal::new("lease"));
    }

    Ok(())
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
    hue: u16,
}

impl Validate for SetViewportColor {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        if self.hue > 360 {
            return Err(InputRefusal::new("hue"));
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetViewportSelection {
    project_id: String,
    lease: String,
    element_id: Option<String>,
}

impl Validate for SetViewportSelection {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        if let Some(id) = &self.element_id {
            uuid::Uuid::try_parse(id).map_err(|_error| InputRefusal::new("elementId"))?;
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
    hue: u16,
}

impl Validate for CommitViewportColor {
    fn validate(&self) -> Result<(), InputRefusal> {
        validate_target(&self.project_id, &self.lease)?;
        uuid::Uuid::try_parse(&self.element_id).map_err(|_error| InputRefusal::new("elementId"))?;

        if self.hue > 360 {
            return Err(InputRefusal::new("hue"));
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
        uuid::Uuid::try_parse(&self.element_id).map_err(|_error| InputRefusal::new("elementId"))?;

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
        uuid::Uuid::try_parse(&self.element_id).map_err(|_error| InputRefusal::new("elementId"))?;

        if !valid_rotation(self.rotation) {
            return Err(InputRefusal::new("rotation"));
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
    const DOCS: &'static str = "Previews the rectangle hue on the current viewport.";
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

struct SetViewportViewCommand;

impl CommandSpec for SetViewportViewCommand {
    const NAME: &'static str = "set_viewport_view";
    const DOCS: &'static str = "Sets the camera origin and zoom for the active viewport lease.";
    type Input = SetViewportView;
    type Output = ();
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
        .command::<SetViewportViewCommand>()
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
    let previewing_geometry = Arc::clone(&viewports);
    let saving_geometry = Arc::clone(&viewports);
    let previewing_rotation = Arc::clone(&viewports);
    let saving_rotation = Arc::clone(&viewports);
    let saving_color = Arc::clone(&viewports);
    base.channel::<FollowViewportChannel, _, _>(move |input| {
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
    .command::<CommitViewportColorCommand, _, _>(move |input| {
        let viewports = Arc::clone(&saving_color);
        async move {
            viewports
                .commit(
                    input.project_id,
                    &input.lease,
                    &input.element_id,
                    input.revision,
                    DocumentEdit::Hue(input.hue),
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
    .command::<SetViewportViewCommand, _, _>(move |input| {
        let viewports = Arc::clone(&viewports);
        async move { viewports.set_view(input).await }
    })
}
