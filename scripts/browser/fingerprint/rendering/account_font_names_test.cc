// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/fonts/account_font_names.h"

#include <array>
#include <cstdint>
#include <string>
#include <vector>

#include <hb-ot.h>
#include <hb-cplusplus.hh>

#include "testing/gtest/include/gtest/gtest.h"

namespace blink {
namespace {

void Append16(std::vector<uint8_t>& bytes, uint16_t value) {
  bytes.push_back(value >> 8);
  bytes.push_back(value & 255);
}

std::vector<uint8_t> Table(std::string full_name = "Actual Full Font Name") {
  const std::array<std::pair<uint16_t, std::string>, 3> names = {{
      {1, "Actual Family"}, {2, "Regular"}, {4, std::move(full_name)}}};
  std::vector<uint8_t> result;
  Append16(result, 0);
  Append16(result, static_cast<uint16_t>(names.size()));
  Append16(result, static_cast<uint16_t>(6 + 12 * names.size()));
  uint16_t offset = 0;
  for (const auto& [identifier, text] : names) {
    Append16(result, 3);
    Append16(result, 1);
    Append16(result, 0x0409);
    Append16(result, identifier);
    Append16(result, static_cast<uint16_t>(text.size() * 2));
    Append16(result, offset);
    offset += static_cast<uint16_t>(text.size() * 2);
  }
  for (const auto& item : names) {
    for (unsigned char character : item.second) {
      Append16(result, character);
    }
  }
  return result;
}

hb_blob_t* SupplyTable(hb_face_t*, hb_tag_t tag, void* data) {
  if (tag != HB_TAG('n', 'a', 'm', 'e')) {
    return hb_blob_get_empty();
  }
  const auto& bytes = *static_cast<std::vector<uint8_t>*>(data);
  return hb_blob_create(reinterpret_cast<const char*>(bytes.data()),
                         static_cast<unsigned>(bytes.size()),
                         HB_MEMORY_MODE_READONLY, nullptr, nullptr);
}

TEST(AccountFontNamesTest, ReadsActualEnglishFamilyStyleAndFullName) {
  auto bytes = Table();
  hb::unique_ptr<hb_face_t> face(
      hb_face_create_for_tables(SupplyTable, &bytes, nullptr));
  auto names = ReadAccountEnglishFontNames(face.get());
  ASSERT_TRUE(names);
  EXPECT_EQ(names->family, "Actual Family");
  EXPECT_EQ(names->full_name, "Actual Full Font Name");
  EXPECT_EQ(names->style, "Regular");
}

TEST(AccountFontNamesTest, MalformedTableDoesNotFallBackToHostLocale) {
  std::vector<uint8_t> bytes = {0, 0, 255, 255, 255, 255};
  hb::unique_ptr<hb_face_t> face(
      hb_face_create_for_tables(SupplyTable, &bytes, nullptr));
  EXPECT_FALSE(ReadAccountEnglishFontNames(face.get()));
}

TEST(AccountFontNamesTest, NamesHaveABoundedLengthAndNoControlCharacters) {
  for (const auto& full_name : {std::string(513, 'a'), std::string("Line\nBreak")}) {
    auto bytes = Table(full_name);
    hb::unique_ptr<hb_face_t> face(
        hb_face_create_for_tables(SupplyTable, &bytes, nullptr));
    EXPECT_FALSE(ReadAccountEnglishFontNames(face.get()));
  }
}

TEST(AccountFontNamesTest, OversizedTableIsRejectedBeforeNameParsing) {
  auto bytes = Table();
  bytes.resize(1024 * 1024 + 1);
  hb::unique_ptr<hb_face_t> face(
      hb_face_create_for_tables(SupplyTable, &bytes, nullptr));
  EXPECT_FALSE(ReadAccountEnglishFontNames(face.get()));
}

}  // namespace
}  // namespace blink
