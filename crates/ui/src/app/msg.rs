//! What views send to the app layer.

use craft::ui::rails::LastUsed;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_tools::Selection;

use crate::canvas::tools::ToolInput;
use crate::shell::dock::PanelId;

/// A message a view posts. The app layer applies them in [`GlyphCraftApp::drain`](super::GlyphCraftApp::drain), after
/// the frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    /// An engine command with explicit targets in its parameters: one undo step.
    Run(CommandRef),
    /// A shell command (`shell::commands`): view and window state, no engine change.
    Shell(CommandRef),
    /// A step of an interaction: a drag previews commands on a snapshot and ends as one undo step or as nothing.
    Preview(Preview),
    /// A step of a change a place has open. Unlike [`Msg::Preview`] it needs no glyph on the canvas, and any other
    /// command commits it first (`GlyphCraftApp::end_change`).
    Change(Preview),
    /// A command a place runs whose reply comes back to it (`places::PlaceCx::ask`).
    Ask(crate::places::Question),
    /// Pointer, modifier or key input for the active tool, in the edited glyph's font units. `drain` hands it to the
    /// toolbox, whose answer comes back as more messages.
    Tool(ToolInput),
    /// View state that is no command: the current tool, the shown glyph, the dock.
    View(ViewMsg),
    /// The answer to a question asked about a font or a project: runs with that font in front, or not at all once it
    /// was closed.
    For(super::about::About, Box<Msg>),
    /// Puts a font in front, for a save of it that waits (`super::saving`).
    Show(super::about::About),
}

/// One step of an interaction (`Session::begin`, `preview`, `commit`, `cancel`).
#[derive(Clone, Debug, PartialEq)]
pub enum Preview {
    /// Take a snapshot of the document; the label names the undo step.
    Begin(String),
    /// Run a command on the snapshot without recording history.
    Update(CommandRef),
    /// Keep the last preview as one undo step.
    Commit,
    /// Put the snapshot back, and the selection as it was at `Begin`.
    Cancel,
}

/// A change to view state.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewMsg {
    /// Make the tool with this id (`glyphcraft_tools::TOOLS`) current.
    SelectTool(&'static str),
    /// The tool each rail slot showed last, as the rail reports it.
    ToolsLastUsed(LastUsed<&'static str>),
    /// Select this, whose numbers are of the drawing the next message's command makes
    /// ([`Tools::select_for_next`](crate::canvas::tools::Tools::select_for_next)). Post it right before that command.
    SelectForNext(Box<Selection>),
    /// A change on the page AI Agents of Settings.
    Agents(crate::control::agents::Change),
    /// Show this glyph in the glyph panels.
    SelectGlyph(String),
    /// Show or hide a panel.
    TogglePanel(PanelId),
    /// The Layers row whose context menu is open; `None` when it closed.
    LayerMenu(Option<String>),
    /// The Text Preview's line length and the lines in view, as its text area reports them.
    TextPreviewArea(crate::shell::text_preview::Area),
    /// The sidebar entry whose context menu is open; `None` when it closed.
    SidebarMenu(Option<Vec<String>>),
    /// The feature code editor asks completions for its code and caret; `None` drops the question.
    FeatureCompletion(Option<crate::shell::font_info_tabs::CompletionAsk>),
    /// The code as typed in the feature code editor; it says `was` once the person came back to that.
    FeatureDraft(crate::shell::font_info_tabs::FeatureDraft),
    /// The feature code editor ended its typing with this code, which goes into the font.
    FeatureLeft(crate::shell::font_info_tabs::FeatureDraft),
    /// The person puts the typed code with this id into its entry, over the code that came there meanwhile.
    FeaturePut(u64),
    /// The person throws the typed code with this id away.
    FeatureDiscard(u64),
    /// The feature code editor placed the caret a snippet left.
    FeatureCaretPlaced,
    /// The feature code editor selected the place of the error the sidebar's error icon jumped to.
    FeatureJumped,
    /// The text of the Features sidebar's filter field.
    FeatureFilter(String),
    /// The height, in points, the divider gave the Features tab's notes field.
    FeatureNotesHeight(f32),
    /// The expanded-code view of the Features tab opens or changes; `None` closes it.
    FeatureExpanded(Option<crate::shell::font_info_tabs::ExpandedView>),
    /// The feature code editor asks a preview of an Alt-clicked name or token; `None` closes it.
    FeaturePreview(Option<crate::shell::font_info_tabs::PreviewAsk>),
    /// The feature code editor's find bar changed, or closed (`None`).
    FeatureFind(Option<crate::shell::font_info_tabs::FindState>),
    /// The Font View cells in view whose glyph has not been checked for compatibility: they are checked next.
    UncheckedCells(Vec<String>),
    /// Font View's search field took the keyboard (`fontView.focusSearch`).
    FontViewSearchFocused,
    /// Font View scrolled to the glyph asked for (`FontViewState::reveal`).
    FontViewRevealed,
    /// A value typed into a List View cell, before the command that sets it; `None` drops a refused one.
    FontViewCell(Option<super::font_view::CellDraft>),
    /// The List View column whose cell in the lead row takes the keyboard next; `None` once it did.
    FontViewEditCell(Option<super::font_view::Column>),
    /// Return in a List View cell: on to the same cell of the glyph in the next row, unless the value was refused.
    FontViewNextCell { glyph: String, column: super::font_view::Column },
    /// A press, drag or release on the Bitmap Glyph Editor's pixel canvas (`shell::bitmap_editor::input`).
    Bitmap(crate::shell::bitmap_editor::BitmapInput),
}

impl Msg {
    /// An engine command `id` with `params`.
    pub fn run(id: &str, params: serde_json::Value) -> Msg {
        Msg::Run(CommandRef::with_params(id, params))
    }

    /// The id of the command the message runs; `None` for view changes, previews and tool input.
    pub fn command_id(&self) -> Option<&str> {
        match self {
            Msg::Run(command) | Msg::Shell(command) => Some(&command.id),
            Msg::Ask(question) => Some(&question.command.id),
            Msg::For(_, inner) => inner.command_id(),
            Msg::View(_) | Msg::Preview(_) | Msg::Change(_) | Msg::Tool(_) | Msg::Show(_) => None,
        }
    }
}
