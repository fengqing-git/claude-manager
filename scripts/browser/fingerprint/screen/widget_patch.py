"""Native widget layout, raster scale and public screen information edits."""


def apply_header(source, once):
    source = once(source,
                  "  Member<ScreenMetricsEmulator> device_emulator_;",
                  """  Member<ScreenMetricsEmulator> device_emulator_;
  std::optional<display::ScreenInfos> cm_original_child_screen_infos_;
  void ConfigureAccountScreen();""")
    return source


def apply_source(source, once):
    source = once(source,
                  '#include "third_party/blink/renderer/core/frame/web_frame_widget_impl.h"',
                  '#include "third_party/blink/renderer/core/frame/web_frame_widget_impl.h"\n'
                  '#include "third_party/blink/renderer/core/frame/account_screen_emulation.h"')
    source = once(source,
                  """  VisualProperties visual_properties(properties);
  if (browser_controls_top_height_override_) {""",
                  """  VisualProperties visual_properties(properties);
  if (CurrentAccountFingerprintIfConfigured() && ForMainFrame()) {
    visual_properties.auto_resize_enabled = false;
  }
  if (browser_controls_top_height_override_) {""")
    source = once(source,
                  """void WebFrameWidgetImpl::ApplyVisualPropertiesSizing(
    const VisualProperties& visual_properties) {
  gfx::Rect new_compositor_viewport_pixel_rect =""",
                  """void WebFrameWidgetImpl::ApplyVisualPropertiesSizing(
    const VisualProperties& properties) {
  VisualProperties visual_properties(properties);
  if (const auto* account = CurrentAccountFingerprintIfConfigured()) {
    if (ForSubframe()) {
      cm_original_child_screen_infos_ = properties.screen_infos;
      visual_properties.screen_infos = AccountScreenInfos(*account);
      if (!View()->MainFrameImpl()) {
        DeviceEmulationParams params;
        params.device_scale_factor =
            properties.screen_infos.current().device_scale_factor;
        SetScreenMetricsEmulationParameters(
            true, params, mojom::blink::DeviceEmulationCacheBehavior::kKeepCache);
      }
    } else if (!DeviceEmulator()) {
      ConfigureAccountScreen();
    }
  }
  gfx::Rect new_compositor_viewport_pixel_rect =""")
    source = once(source,
                  """  // If changing fullscreen from one display to another, the fullscreen
  // granted state will not change, but we still need to resolve promises""",
                  """  if (CurrentAccountFingerprintIfConfigured()) {
    return false;
  }
  // If changing fullscreen from one display to another, the fullscreen
  // granted state will not change, but we still need to resolve promises""")
    source = once(source,
                  "void WebFrameWidgetImpl::EnableDeviceEmulation(\n",
                  """void WebFrameWidgetImpl::ConfigureAccountScreen() {
  const auto* account = CurrentAccountFingerprintIfConfigured();
  if (!account || !widget_base_ || widget_base_->WillBeDestroyed()) {
    return;
  }
  if (ForMainFrame()) {
    if (!AutoResizeMode()) {
      EnableDeviceEmulation(
          AccountScreenEmulation(*account, gfx::Size(), false),
          mojom::blink::DeviceEmulationCacheBehavior::kKeepCache);
    }
    return;
  }
  if (!cm_original_child_screen_infos_) {
    cm_original_child_screen_infos_ = widget_base_->screen_infos();
  }
  if (!View()->MainFrameImpl()) {
    DeviceEmulationParams params;
    params.device_scale_factor =
        cm_original_child_screen_infos_->current().device_scale_factor;
    SetScreenMetricsEmulationParameters(
        true, params, mojom::blink::DeviceEmulationCacheBehavior::kKeepCache);
  }
  widget_base_->UpdateScreenInfo(AccountScreenInfos(*account));
}

void WebFrameWidgetImpl::EnableDeviceEmulation(
""")
    source = once(source,
                  """void WebFrameWidgetImpl::DisableDeviceEmulation() {
  if (device_emulator_ && widget_base_ && !widget_base_->WillBeDestroyed()) {""",
                  """void WebFrameWidgetImpl::DisableDeviceEmulation() {
  if (ForMainFrame() && CurrentAccountFingerprintIfConfigured() &&
      widget_base_ && !widget_base_->WillBeDestroyed()) {
    ConfigureAccountScreen();
    return;
  }
  if (device_emulator_ && widget_base_ && !widget_base_->WillBeDestroyed()) {""")
    source = once(source,
                  """  DCHECK(!non_composited_client_);  // Assure only one initialize is called.
  widget_base_->InitializeCompositing(""",
                  """  DCHECK(!non_composited_client_);  // Assure only one initialize is called.
  if (ForSubframe() && CurrentAccountFingerprintIfConfigured()) {
    cm_original_child_screen_infos_ = screen_infos;
  }
  widget_base_->InitializeCompositing(""")
    source = once(source,
                  """  probe::DidInitializeFrameWidget(local_root_->GetFrame());
  local_root_->GetFrame()->NotifyFrameWidgetCreated();""",
                  """  ConfigureAccountScreen();
  probe::DidInitializeFrameWidget(local_root_->GetFrame());
  local_root_->GetFrame()->NotifyFrameWidgetCreated();""")
    source = once(source,
                  """    return device_emulator_->GetOriginalScreenInfo();
  }
  return widget_base_->GetScreenInfo();""",
                  """    return device_emulator_->GetOriginalScreenInfo();
  }
  if (cm_original_child_screen_infos_) {
    return cm_original_child_screen_infos_->current();
  }
  return widget_base_->GetScreenInfo();""")
    source = once(source,
                  """    return device_emulator_->original_screen_infos();
  }
  return widget_base_->screen_infos();""",
                  """    return device_emulator_->original_screen_infos();
  }
  if (cm_original_child_screen_infos_) {
    return *cm_original_child_screen_infos_;
  }
  return widget_base_->screen_infos();""")
    source = once(source,
                  """gfx::Rect WebFrameWidgetImpl::WindowRect() {
  return widget_base_->WindowRect();""",
                  """gfx::Rect WebFrameWidgetImpl::WindowRect() {
  if (const auto* account = CurrentAccountFingerprintIfConfigured()) {
    const bool fullscreen =
        is_fullscreen_granted_ ||
        DisplayMode() == mojom::blink::DisplayMode::kFullscreen ||
        WindowShowState() == ui::mojom::blink::WindowShowState::kFullscreen;
    return AccountScreen(*account).window_rect(fullscreen);
  }
  return widget_base_->WindowRect();""")
    source = once(source,
                  """  const bool window_screen_has_changed =
      !Screen::AreWebExposedScreenPropertiesEqual(
          previous_original_screen_infos.current(),
          original_screen_infos.current());

  const bool color_gamut_changed =
      color_space_utilities::GetColorSpaceGamut(
          previous_original_screen_infos.current()) !=
      color_space_utilities::GetColorSpaceGamut(
          original_screen_infos.current());""",
                  """  display::ScreenInfos web_screen_infos = original_screen_infos;
  display::ScreenInfos previous_web_screen_infos = previous_original_screen_infos;
  if (const auto* account = CurrentAccountFingerprintIfConfigured()) {
    web_screen_infos = AccountScreenInfos(*account);
    previous_web_screen_infos = web_screen_infos;
  }
  const bool window_screen_has_changed =
      !Screen::AreWebExposedScreenPropertiesEqual(
          previous_web_screen_infos.current(), web_screen_infos.current());

  const bool color_gamut_changed =
      color_space_utilities::GetColorSpaceGamut(
          previous_web_screen_infos.current()) !=
      color_space_utilities::GetColorSpaceGamut(web_screen_infos.current());""")
    source = once(source,
                  """      [&original_screen_infos, window_screen_has_changed,
       color_gamut_changed](WebLocalFrameImpl* local_frame) {
        auto* screen = local_frame->GetFrame()->DomWindow()->screen();
        screen->UpdateDisplayId(original_screen_infos.current().display_id);
        CoreInitializer::GetInstance().DidUpdateScreens(
            *local_frame->GetFrame(), original_screen_infos);""",
                  """      [&web_screen_infos, window_screen_has_changed,
       color_gamut_changed](WebLocalFrameImpl* local_frame) {
        auto* screen = local_frame->GetFrame()->DomWindow()->screen();
        screen->UpdateDisplayId(web_screen_infos.current().display_id);
        CoreInitializer::GetInstance().DidUpdateScreens(
            *local_frame->GetFrame(), web_screen_infos);""")
    return source
