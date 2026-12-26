//! Declarative Valve VGUI2 interpreter, 12-control library, MOTD HTML subset renderer,
//! and `.res` layout runtime with server/mod override hot-reloading.

pub mod border;
pub mod button;
pub mod combo;
pub mod controls;
pub mod dialog;
pub mod fallback_text;
pub mod focus;
pub mod font_atlas;
pub mod form;
pub mod html;
pub mod list_view;
pub mod menu;
pub mod property;
pub mod runtime;
pub mod scroll_bar;
pub mod slider;

pub use border::{
    TrackerBorder, paint_tracker_border, paint_tracker_focus_frame, tracker_border_inside,
    tracker_color,
};
pub use button::{
    draw_tracker_button_rect, draw_tracker_check_button_rect, draw_tracker_icon_button_rect,
    draw_tracker_radio_button_rect, draw_tracker_toggle_button_rect,
};
pub use combo::{ComboRows, draw_tracker_combo_box_rect, draw_tracker_combo_box_with_rows};
pub use controls::{
    ListColumn, ListSortDir, TrackerCtx, VguiComboState, VguiControlState, VguiListPanelState,
    VguiPropertySheetState, VguiRichTextState, VguiSliderState, draw_tracker_close_button,
    draw_tracker_rich_text_rect, draw_tracker_text_entry_rect, focus_tracker_text_entry,
    paint_tracker_bevel_rect, paint_tracker_label_rect, paint_tracker_size_grip,
    paint_tracker_title, set_tracker_text_cursor, tracker_close_button_rect, tracker_text_entry_id,
};
pub use dialog::{DialogLook, DialogState, MessageTexts, moved_window};
pub use focus::{WindowFocus, take_key};
pub use font_atlas::{VguiFontAtlas, VguiTextDrawOpts};
pub use form::{TrackerForm, localized};
pub use html::{
    HtmlBarColors, HtmlDoc, HtmlText, HtmlView, paint_html_doc_vgui, parse_html_doc,
    parse_html_page, show_html_page,
};
pub use list_view::{ListEvents, TrackerColumn, TrackerListView, draw_tracker_list_view};
pub use menu::{MenuRow, PopupMenu};
pub use property::{
    PROPERTY_BUTTONS, PropertyPlaces, SheetPage, TAB_WIDTH, WindowEvents, WindowParts,
    draw_property_sheet, draw_tracker_window, draw_tracker_window_with, property_tabs_width,
    tracker_client_area,
};
pub use runtime::{
    TrackerButtonCfg, VguiEvent, VguiLayoutNode, VguiRuntime, VguiSchemeKind, VguiUiSound,
    client_ui_viewport, install_marlett_into_egui, install_scheme_fonts_into_egui, modal_backdrop,
    resolve_vgui_text_color,
};
pub use scroll_bar::{
    ScrollRange, WHEEL_ROWS, draw_tracker_scroll_bar, draw_tracker_scroll_bar_by, wheel_notches,
};
pub use slider::{draw_tracker_slider_if, draw_tracker_slider_rect};
