// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "base/functional/bind.h"
#include "base/test/launcher/unit_test_launcher.h"
#include "base/test/scoped_feature_list.h"
#include "base/test/test_suite.h"
#include "third_party/blink/renderer/platform/wtf/allocator/partitions.h"
#include "third_party/blink/renderer/platform/wtf/wtf.h"

namespace {

class AccountRenderingTestSuite final : public base::TestSuite {
 public:
  AccountRenderingTestSuite(int argc, char** argv) : TestSuite(argc, argv) {}

 protected:
  void Initialize() override {
    TestSuite::Initialize();
    features_.InitWithFeatures({}, {});
    blink::Partitions::Initialize();
    blink::InitializeWtf();
  }

 private:
  base::test::ScopedFeatureList features_;
};

}  // namespace

int main(int argc, char** argv) {
  AccountRenderingTestSuite suite(argc, argv);
  return base::LaunchUnitTests(
      argc, argv,
      base::BindOnce(&base::TestSuite::Run, base::Unretained(&suite)));
}
