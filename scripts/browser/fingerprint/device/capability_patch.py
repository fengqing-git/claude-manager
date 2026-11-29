"""Bound public capabilities and native validation to the same real-supported profile."""

PLATFORM = "third_party/blink/renderer/platform/"


def webgl(source, once, include):
    source = include(source,
                     '#include "third_party/blink/renderer/modules/webgl/webgl_rendering_context_base.h"',
                     [PLATFORM + "graphics/account_webgpu_policy.h"])
    changes = (
        ("  ContextGL()->GetIntegerv(GL_MAX_TEXTURE_SIZE, &max_texture_size_);",
         "max_texture_size_", 8192),
        ("  ContextGL()->GetIntegerv(GL_MAX_CUBE_MAP_TEXTURE_SIZE,\n"
         "                           &max_cube_map_texture_size_);",
         "max_cube_map_texture_size_", 8192),
        ("    ContextGL()->GetIntegerv(GL_MAX_3D_TEXTURE_SIZE, &max3d_texture_size_);",
         "max3d_texture_size_", 2048),
        ("    ContextGL()->GetIntegerv(GL_MAX_ARRAY_TEXTURE_LAYERS,\n"
         "                             &max_array_texture_layers_);",
         "max_array_texture_layers_", 256),
        ("  ContextGL()->GetIntegerv(GL_MAX_RENDERBUFFER_SIZE, &max_renderbuffer_size_);",
         "max_renderbuffer_size_", 8192),
    )
    for anchor, member, baseline in changes:
        indent = "    " if member in {"max3d_texture_size_", "max_array_texture_layers_"} else "  "
        source = once(source, anchor, anchor + "\n" + indent +
                      "if (CurrentAccountFingerprint()) {\n" + indent + "  " + member +
                      " = AccountWebGlDimensionMaximum(" + member + ", " + str(baseline) +
                      ");\n" + indent + "}")
    anchor = """  GLint value = 0;
  if (!isContextLost()) {
    ContextGL()->GetIntegerv(pname, &value);
    switch (pname) {"""
    replacement = """  GLint value = 0;
  if (!isContextLost()) {
    if (CurrentAccountFingerprint()) {
      switch (pname) {
        case GL_MAX_TEXTURE_SIZE:
          return WebGLAny(script_state, max_texture_size_);
        case GL_MAX_CUBE_MAP_TEXTURE_SIZE:
          return WebGLAny(script_state, max_cube_map_texture_size_);
        case GL_MAX_RENDERBUFFER_SIZE:
          return WebGLAny(script_state, max_renderbuffer_size_);
        case GL_MAX_3D_TEXTURE_SIZE:
          return WebGLAny(script_state, max3d_texture_size_);
        case GL_MAX_ARRAY_TEXTURE_LAYERS:
          return WebGLAny(script_state, max_array_texture_layers_);
        default:
          break;
      }
    }
    ContextGL()->GetIntegerv(pname, &value);
    switch (pname) {"""
    return once(source, anchor, replacement)


def adapter(source, once, include):
    source = include(source,
                     '#include "third_party/blink/renderer/modules/webgpu/gpu_adapter.h"',
                     [PLATFORM + "account_fingerprint.h",
                      PLATFORM + "graphics/account_webgpu_policy.h"])
    source = once(source, """  GetHandle().GetLimits(limits.GetLinked());
  limits_ = MakeGarbageCollected<GPUSupportedLimits>(limits);""", """  GetHandle().GetLimits(limits.GetLinked());
  if (CurrentAccountFingerprint()) {
    ApplyAccountWebGpuLimits(limits);
  }
  limits_ = MakeGarbageCollected<GPUSupportedLimits>(limits);""")
    return once(source, """  // Use a set to prevent duplicate features.
  HashSet<wgpu::FeatureName> required_features_set;""", """  if (CurrentAccountFingerprint() &&
      !AccountWebGpuRequestWithinLimits(required_limits, *limits_)) {
    resolver->RejectWithDOMException(
        DOMExceptionCode::kOperationError,
        "Required limits exceed the adapter's supported limits.");
    return promise;
  }

  // Use a set to prevent duplicate features.
  HashSet<wgpu::FeatureName> required_features_set;""")


def features(source, once, include):
    source = include(source,
                     '#include "third_party/blink/renderer/modules/webgpu/gpu_supported_features.h"',
                     [PLATFORM + "account_fingerprint.h",
                      PLATFORM + "graphics/account_webgpu_policy.h"])
    return once(source, """  // features_ and features_bitset_ must be kept synched.
  features_.insert(feature_name.AsString());""", """  if (CurrentAccountFingerprint() &&
      !AccountWebGpuFeatureAllowed(feature_name.AsString().Utf8())) {
    return;
  }
  // features_ and features_bitset_ must be kept synched.
  features_.insert(feature_name.AsString());""")
