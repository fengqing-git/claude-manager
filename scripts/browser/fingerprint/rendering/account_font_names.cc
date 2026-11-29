// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/fonts/account_font_names.h"

#include <array>
#include <string_view>
#include <utility>

#include <hb-ot.h>
#include <hb-cplusplus.hh>

#include "third_party/blink/renderer/platform/fonts/font_platform_data.h"
#include "third_party/blink/renderer/platform/fonts/shaping/harfbuzz_face.h"
#include "third_party/skia/include/core/SkTypeface.h"

namespace blink {

namespace {

constexpr unsigned kMaximumNameBytes = 512;
constexpr unsigned kMaximumNameTableBytes = 1024 * 1024;

std::optional<String> ReadName(hb_face_t* face, hb_ot_name_id_t identifier) {
  const unsigned expected = hb_ot_name_get_utf8(
      face, identifier, HB_LANGUAGE_INVALID, nullptr, nullptr);
  if (expected == 0 || expected > kMaximumNameBytes) {
    return std::nullopt;
  }
  std::array<char, kMaximumNameBytes + 1> buffer = {};
  unsigned written = static_cast<unsigned>(buffer.size());
  const unsigned required = hb_ot_name_get_utf8(
      face, identifier, HB_LANGUAGE_INVALID, &written, buffer.data());
  if (required != expected || written != expected) {
    return std::nullopt;
  }
  for (unsigned index = 0; index < written; ++index) {
    const auto character = static_cast<unsigned char>(buffer[index]);
    if (character < 0x20 || character == 0x7f) {
      return std::nullopt;
    }
  }
  String name = String::FromUtf8(std::string_view(buffer.data(), written));
  return name.IsNull() ? std::nullopt : std::make_optional(std::move(name));
}

}  // namespace

std::optional<AccountFontNames> ReadAccountEnglishFontNames(hb_face_t* face) {
  if (!face) {
    return std::nullopt;
  }
  hb::unique_ptr<hb_blob_t> name_table(
      hb_face_reference_table(face, HB_TAG('n', 'a', 'm', 'e')));
  const unsigned size = hb_blob_get_length(name_table.get());
  if (size == 0 || size > kMaximumNameTableBytes) {
    return std::nullopt;
  }
  auto family = ReadName(face, HB_OT_NAME_ID_FONT_FAMILY);
  auto style = ReadName(face, HB_OT_NAME_ID_FONT_SUBFAMILY);
  auto full_name = ReadName(face, HB_OT_NAME_ID_FULL_NAME);
  if (!family || !style || !full_name) {
    return std::nullopt;
  }
  return AccountFontNames{std::move(*family), std::move(*full_name),
                          std::move(*style)};
}

std::optional<AccountFontNames> AccountEnglishFontNames(
    const FontPlatformData& platform_data) {
  const SkTypeface* typeface = platform_data.Typeface();
  if (!typeface ||
      typeface->getTableSize(SkSetFourByteTag('n', 'a', 'm', 'e')) >
          kMaximumNameTableBytes) {
    return std::nullopt;
  }
  HarfBuzzFace* face = platform_data.GetHarfBuzzFace();
  if (!face) {
    return std::nullopt;
  }
  return ReadAccountEnglishFontNames(hb_font_get_face(face->GetScaledFont()));
}

}  // namespace blink
