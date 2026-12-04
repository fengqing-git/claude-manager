// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/account_fingerprint.h"

#include <algorithm>
#include <bit>
#include <limits>
#include <optional>

#include "base/check.h"
#include "base/no_destructor.h"
#include "base/numerics/checked_math.h"
#include "base/synchronization/lock.h"
#include "crypto/hmac.h"
#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"
#include "third_party/blink/public/platform/web_account_fingerprint.h"

namespace blink {

namespace {

// A fixed public profile for a process that must apply an account profile but
// has not received it yet. Algorithm 1 keeps readbacks and GPU names masked.
constexpr std::array<uint8_t, 32> kNeutralSeed = {};
constexpr unsigned kNeutralAlgorithm = 1;

struct FingerprintState {
  base::Lock lock;
  bool is_required = false;
  std::array<uint8_t, 32> seed = {};
  // Both are emplaced at most once and never reset, so returned pointers stay
  // valid for the life of the process.
  std::optional<AccountFingerprint> fingerprint;
  std::optional<AccountFingerprint> neutral;
};

FingerprintState& State() {
  static base::NoDestructor<FingerprintState> state;
  return *state;
}

const AccountFingerprint* CurrentLocked(FingerprintState& state) {
  if (state.fingerprint) {
    return &*state.fingerprint;
  }
  if (!state.is_required) {
    return nullptr;
  }
  if (!state.neutral) {
    state.neutral.emplace(kNeutralSeed, kNeutralAlgorithm);
  }
  return &*state.neutral;
}

void StoreBigEndian(base::span<uint8_t, 4> destination, uint32_t value) {
  for (size_t index = 0; index < destination.size(); ++index) {
    destination[index] = static_cast<uint8_t>(value >> (24 - index * 8));
  }
}

}  // namespace

AccountFingerprint::AccountFingerprint(const std::array<uint8_t, 32>& seed,
                                       unsigned algorithm_version)
    : seed_(seed), algorithm_version_(algorithm_version) {
  CHECK(algorithm_version == 1 || algorithm_version == 2);
}

uint32_t AccountFingerprint::ProfileWord(uint32_t domain,
                                         uint32_t index) const {
  return AccountProfileWord(seed_, domain, index);
}

std::array<uint8_t, 32> AccountFingerprint::Mask(bool audio,
                                                 uint32_t first,
                                                 uint32_t second) const {
  std::array<uint8_t, 16> message = {'C',
                                     'M',
                                     audio ? uint8_t{'A'} : uint8_t{'C'},
                                     'F',
                                     'P',
                                     0,
                                     0,
                                     kAlgorithmVersion};
  StoreBigEndian(base::span(message).subspan<8, 4>(), first);
  StoreBigEndian(base::span(message).subspan<12, 4>(), second);
  return crypto::hmac::SignSha256(seed_, message);
}

bool AccountFingerprint::PerturbOpaqueRgba8(base::span<uint8_t> pixels,
                                            int width,
                                            int height,
                                            size_t row_bytes,
                                            bool is_bgra,
                                            int origin_x,
                                            int origin_y) const {
  if (width <= 0 || height <= 0) {
    return false;
  }
  const auto minimum_row =
      base::CheckMul(static_cast<size_t>(width), size_t{4});
  if (!minimum_row.IsValid() || row_bytes < minimum_row.ValueOrDie()) {
    return false;
  }
  const auto required = base::CheckAdd(
      base::CheckMul(static_cast<size_t>(height - 1), row_bytes), minimum_row);
  if (!required.IsValid() || required.ValueOrDie() > pixels.size()) {
    return false;
  }
  if (UsesNativeReadbacks()) {
    return true;
  }
  const std::array<size_t, 3> channels =
      is_bgra ? std::array<size_t, 3>{2, 1, 0} : std::array<size_t, 3>{0, 1, 2};
  for (int y = 0; y < height; ++y) {
    const int64_t global_y = static_cast<int64_t>(origin_y) + y;
    if (global_y < 0 || global_y > std::numeric_limits<uint32_t>::max()) {
      continue;
    }
    auto row = pixels.subspan(static_cast<size_t>(y) * row_bytes,
                              minimum_row.ValueOrDie());
    uint32_t current_block = std::numeric_limits<uint32_t>::max();
    std::array<uint8_t, 32> mask = {};
    for (int x = 0; x < width; ++x) {
      auto pixel = row.subspan(static_cast<size_t>(x) * 4, size_t{4});
      const int64_t global_x = static_cast<int64_t>(origin_x) + x;
      // Preserve transparent pixels and all premultiplied edge colors.
      if (pixel[3] != 255 || global_x < 0 ||
          global_x > std::numeric_limits<uint32_t>::max()) {
        continue;
      }
      const auto position = static_cast<uint32_t>(global_x);
      const uint32_t block = position / 8;
      if (block != current_block) {
        mask = Mask(false, static_cast<uint32_t>(global_y), block);
        current_block = block;
      }
      for (size_t channel = 0; channel < channels.size(); ++channel) {
        const size_t index = channels[channel];
        pixel[index] = static_cast<uint8_t>(
            (pixel[index] & 0xfe) | (mask[(position % 8) * 3 + channel] & 1));
      }
    }
  }
  return true;
}

bool AccountFingerprint::PerturbAudio(base::span<float> samples,
                                      uint32_t channel,
                                      uint64_t first_frame) const {
  static_assert(sizeof(float) == sizeof(uint32_t));
  static_assert(std::numeric_limits<float>::is_iec559);
  if (samples.size() >
      (uint64_t{std::numeric_limits<uint32_t>::max()} + 1) * 32) {
    return false;
  }
  if (UsesNativeReadbacks()) {
    return true;
  }
  for (size_t offset = 0; offset < samples.size();) {
    // An endless rendering may wrap; the mask then repeats.
    const uint64_t frame = first_frame + offset;
    const size_t skipped = static_cast<size_t>(frame % 32);
    const auto mask = Mask(true, channel, static_cast<uint32_t>(frame / 32));
    const size_t count = std::min(32 - skipped, samples.size() - offset);
    auto block = samples.subspan(offset, count);
    for (size_t index = 0; index < block.size(); ++index) {
      const uint32_t bits = std::bit_cast<uint32_t>(block[index]);
      const uint32_t exponent = bits & 0x7f800000;
      // Keep silence, subnormals, NaN and infinity bit-for-bit unchanged.
      if (exponent != 0 && exponent != 0x7f800000) {
        block[index] = std::bit_cast<float>((bits & ~uint32_t{3}) |
                                            (mask[skipped + index] & uint32_t{3}));
      }
    }
    offset += count;
  }
  return true;
}

void WebAccountFingerprint::RequireConfiguration() {
  auto& state = State();
  base::AutoLock guard(state.lock);
  state.is_required = true;
}

bool WebAccountFingerprint::Configure(const std::array<uint8_t, 32>& seed,
                                      unsigned algorithm_version) {
  auto& state = State();
  base::AutoLock guard(state.lock);
  if (state.fingerprint) {
    // Startup and the initial configuration message both carry the browser's
    // single immutable account value; another one would mix two accounts.
    CHECK(state.seed == seed &&
          state.fingerprint->algorithm_version() == algorithm_version);
    return false;
  }
  state.fingerprint.emplace(seed, algorithm_version);
  state.seed = seed;
  return true;
}

const AccountFingerprint* CurrentAccountFingerprint() {
  auto& state = State();
  base::AutoLock guard(state.lock);
  return CurrentLocked(state);
}

const AccountFingerprint* CurrentAccountFingerprintIfConfigured() {
  return CurrentAccountFingerprint();
}

}  // namespace blink
