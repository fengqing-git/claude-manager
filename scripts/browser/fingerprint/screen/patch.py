"""Restore native screen paths; every listed source stays upstream byte for byte."""

CORE = "third_party/blink/renderer/core/frame/"
ADDITIONS = {}

# Keep restoration paths in the product layer baseline inventory.
PATHS = (
    CORE + "web_frame_widget_impl.h",
    CORE + "web_frame_widget_impl.cc",
    CORE + "screen_metrics_emulator.h",
    CORE + "screen_metrics_emulator.cc",
    CORE + "fullscreen_controller.cc",
    CORE + "screen.cc",
    "third_party/blink/renderer/core/events/mouse_event.cc",
    "third_party/blink/renderer/core/input/touch_event_manager.cc",
    "third_party/blink/renderer/core/html/forms/external_popup_menu.cc",
    "third_party/blink/renderer/core/events/wheel_event.cc",
    "third_party/blink/renderer/core/events/simulated_event_util.cc",
)

ANCHORS = dict(zip(PATHS, (
    "#ifndef THIRD_PARTY_BLINK_RENDERER_CORE_FRAME_WEB_FRAME_WIDGET_IMPL_H_",
    "gfx::Rect WebFrameWidgetImpl::ViewRect() {",
    "#ifndef THIRD_PARTY_BLINK_RENDERER_CORE_FRAME_SCREEN_METRICS_EMULATOR_H_",
    "void ScreenMetricsEmulator::Apply(",
    "void FullscreenController::EnterFullscreen(LocalFrame& frame,",
    "const display::ScreenInfo& Screen::GetScreenInfo() const {",
    "void MouseEvent::SetCoordinatesFromWebPointerProperties(",
    "Touch* TouchEventManager::CreateDomTouch(",
    "void ExternalPopupMenu::Show(PopupMenu::ShowEventType) {",
    "WheelEvent::WheelEvent(const WebMouseWheelEvent& event, LocalDOMWindow& window)",
    "void PopulateMouseEventInitCoordinates(",
)))

RETIRED_MARKERS = (
    "AccountScreen", "account_screen_", "cm_original_child_screen_infos_",
    "cm_account_fullscreen_", "DevicePixelRatioForNativeWheel",
    "CurrentAccountFingerprint(", "CurrentAccountFingerprintIfConfigured(",
)


def apply(path, source):
    if path not in ANCHORS or source.count(ANCHORS[path]) != 1:
        raise ValueError("Unexpected or ambiguous native screen baseline")
    if any(marker in source for marker in RETIRED_MARKERS):
        raise ValueError("Expected the verified baseline without screen overrides")
    # Screen values stay native, and renderers are configured before their
    # first task, so screen.cc no longer needs an aborting seed guard either.
    return source
