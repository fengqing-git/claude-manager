"""Apply account profiles through the existing native device emulator."""


def apply_header(source, once):
    return once(source,
                "  DeviceEmulationParams emulation_params_;",
                "  DeviceEmulationParams emulation_params_;\n"
                "  bool cm_account_fullscreen_ = false;")


def apply_source(source, once):
    source = once(source,
                  '#include "third_party/blink/renderer/core/frame/web_frame_widget_impl.h"',
                  '#include "third_party/blink/renderer/core/frame/web_frame_widget_impl.h"\n'
                  '#include "third_party/blink/renderer/core/frame/account_screen_emulation.h"')
    source = once(source,
                  """    const mojom::blink::DeviceEmulationCacheBehavior& cache_behavior) {
  // The WidgetScreenRect gets derived""",
                  """    const mojom::blink::DeviceEmulationCacheBehavior& cache_behavior) {
  const auto* account = CurrentAccountFingerprintIfConfigured();
  if (account) {
    emulation_params_ = AccountScreenEmulation(
        *account, original_widget_size_dips_, cm_account_fullscreen_);
  }
  // The WidgetScreenRect gets derived""")
    source = once(source,
                  """  const display::ScreenInfo& original_screen_info =
      original_screen_infos_.current();""",
                  """  if (account) {
    const auto profile = AccountScreen(*account);
    widget_pos = profile.view_rect(cm_account_fullscreen_).origin();
    window_pos = profile.window_rect(cm_account_fullscreen_).origin();
    window_size = profile.window_rect(cm_account_fullscreen_).size();
  }

  const display::ScreenInfo& original_screen_info =
      original_screen_infos_.current();""")
    source = once(source,
                  """  emulated_screen_info.orientation_angle = orientation_angle;
  frame_widget_->SetScreenInfoAndSize(emulated_screen_infos,""",
                  """  emulated_screen_info.orientation_angle = orientation_angle;
  if (account) {
    emulated_screen_infos = AccountScreenInfos(*account);
  }
  const gfx::Size visible_viewport_size = account
      ? frame_widget_->DIPsToCeiledBlinkSpace(widget_size)
      : widget_size;
  frame_widget_->SetScreenInfoAndSize(emulated_screen_infos,""")
    source = once(source,
                  "/*visible_viewport_size=*/widget_size);",
                  "/*visible_viewport_size=*/visible_viewport_size);")
    return once(source,
                """  original_screen_infos_ = visual_properties.screen_infos;

  original_widget_size_dips_""",
                """  original_screen_infos_ = visual_properties.screen_infos;
  cm_account_fullscreen_ =
      visual_properties.is_fullscreen_granted ||
      visual_properties.display_mode == mojom::DisplayMode::kFullscreen ||
      visual_properties.window_show_state ==
          ui::mojom::WindowShowState::kFullscreen;

  original_widget_size_dips_""")
