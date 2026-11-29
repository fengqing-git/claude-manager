// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_GPU_LABELS_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_GPU_LABELS_H_

#include "third_party/blink/renderer/platform/wtf/text/wtf_string.h"

namespace blink {

inline String AccountGpuVendor(const String& value) {
  if (value.FindIgnoringAsciiCase("apple") != String::npos) {
    return String("Apple Inc.");
  }
  if (value.FindIgnoringAsciiCase("nvidia") != String::npos) {
    return String("NVIDIA Corporation");
  }
  if (value.FindIgnoringAsciiCase("amd") != String::npos ||
      value.FindIgnoringAsciiCase("ati technologies") != String::npos ||
      value.FindIgnoringAsciiCase("ati radeon") != String::npos) {
    return String("ATI Technologies Inc.");
  }
  if (value.FindIgnoringAsciiCase("intel") != String::npos) {
    return String("Intel Inc.");
  }
  if (value.FindIgnoringAsciiCase("qualcomm") != String::npos) {
    return String("Qualcomm");
  }
  if (value.FindIgnoringAsciiCase("arm") != String::npos) {
    return String("ARM");
  }
  if (value.FindIgnoringAsciiCase("microsoft") != String::npos) {
    return String("Microsoft");
  }
  if (value.FindIgnoringAsciiCase("google") != String::npos ||
      value.FindIgnoringAsciiCase("swiftshader") != String::npos) {
    return String("Google Inc.");
  }
  return String();
}

inline String AccountGpuRenderer(const String& value) {
  const String vendor = AccountGpuVendor(value);
  if (vendor == "Apple Inc.") {
    return String("Apple GPU");
  }
  if (vendor == "ATI Technologies Inc.") {
    return String("AMD GPU");
  }
  if (vendor == "NVIDIA Corporation") {
    return String("NVIDIA GPU");
  }
  if (vendor == "Intel Inc.") {
    return String("Intel GPU");
  }
  if (vendor == "Microsoft") {
    return String("Microsoft GPU");
  }
  if (vendor == "Google Inc.") {
    return String("Google GPU");
  }
  if (vendor == "Qualcomm") {
    return String("Qualcomm GPU");
  }
  if (vendor == "ARM") {
    return String("ARM GPU");
  }
  return String("GPU");
}

}  // namespace blink

#endif
