"""Account-key and offline-profile-copy integration, after the shared layers."""

from pathlib import Path

HERE = Path(__file__).resolve().parent
PATHS = (
    "chrome/common/BUILD.gn",
    "chrome/common/cm_browser_config.h",
    "chrome/common/cm_browser_config.cc",
    "chrome/common/cm_browser_config_test.cc",
    "chrome/common/cm_browser_devtools_wire_test.cc",
    "chrome/common/cm_browser_mode.h",
    "chrome/common/cm_browser_mode.cc",
    "chrome/app/chrome_main_delegate.cc",
    "chrome/browser/browser_process_impl.cc",
    "chrome/browser/profiles/profile_impl.cc",
    "chrome/browser/net/profile_network_context_service.cc",
    "chrome/browser/cm_browser_control.cc",
    "services/preferences/tracked/pref_hash_calculator.cc",
    "components/os_crypt/common/keychain_password_mac.h",
    "components/os_crypt/common/keychain_password_mac.mm",
    "components/os_crypt/async/browser/keychain_key_provider.h",
    "components/os_crypt/async/browser/keychain_key_provider.mm",
    "third_party/leveldatabase/src/db/log_reader.h",
    "third_party/leveldatabase/src/db/write_batch_internal.h",
    "third_party/leveldatabase/src/db/dbformat.h",
)
PRESERVE_FORMATTING = (
    "services/preferences/tracked/pref_hash_calculator.cc",
    "third_party/leveldatabase/src/db/log_reader.h",
    "third_party/leveldatabase/src/db/write_batch_internal.h",
    "third_party/leveldatabase/src/db/dbformat.h",
)
NAMES = (
    "config", "key_provider", "io", "value", "sql", "prefs", "files", "marker", "entry", "leveldb", "paths", "guard", "guard_leveldb", "readonly_sql", "loader",
)
ADDITIONS = {
    "chrome/common/cm_profile_" + ("key_provider" if name == "key_provider" else "crypto_" + name) + suffix:
    HERE / ("cm_profile_" + ("key_provider" if name == "key_provider" else "crypto_" + name) + suffix)
    for name in NAMES for suffix in (".h", ".cc")
}
ADDITIONS["chrome/common/cm_profile_crypto_unittest.cc"] = HERE / "cm_profile_crypto_unittest.cc"
ADDITIONS["chrome/common/cm_profile_crypto_pref_consumer_unittest.cc"] = HERE / "cm_profile_crypto_pref_consumer_unittest.cc"
ADDITIONS["chrome/common/cm_profile_crypto_keychain_unittest.mm"] = HERE / "cm_profile_crypto_keychain_unittest.mm"
ADDITIONS["chrome/common/cm_profile_crypto_guard_unittest.cc"] = HERE / "cm_profile_crypto_guard_unittest.cc"


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing account-crypto anchor: " + before[:100])
    return source.replace(before, after, 1)


def include(source, anchor, header):
    return once(source, '#include "' + anchor + '"',
                '#include "' + anchor + '"\n#include "' + header + '"')


def apply(path, source):
    if path == "third_party/leveldatabase/src/db/log_reader.h":
        source = once(source, "class Reader {", "class LEVELDB_EXPORT Reader {")
        return once(source, "  class Reporter {", "  class LEVELDB_EXPORT Reporter {")
    if path == "third_party/leveldatabase/src/db/write_batch_internal.h":
        return once(source, "class WriteBatchInternal {", "class LEVELDB_EXPORT WriteBatchInternal {")
    if path == "third_party/leveldatabase/src/db/dbformat.h":
        return once(source, "class InternalKeyComparator : public Comparator {",
                    "class LEVELDB_EXPORT InternalKeyComparator : public Comparator {")
    if path == "components/os_crypt/common/keychain_password_mac.h":
        return once(source, '  std::string GetPassword() const;',
                    '  // Existing-only callers never create a missing shared keychain entry.\n'
                    '  std::string GetPassword(bool allow_create = true) const;')
    if path == "components/os_crypt/common/keychain_password_mac.mm":
        source = once(source, 'std::string KeychainPassword::GetPassword() const {',
                      'std::string KeychainPassword::GetPassword(bool allow_create) const {')
        return once(source, '    return AddRandomPasswordToKeychain(*keychain_, GetServiceName(),',
                    '    if (!allow_create) { return std::string(); }\n'
                    '    return AddRandomPasswordToKeychain(*keychain_, GetServiceName(),')
    if path == "components/os_crypt/async/browser/keychain_key_provider.h":
        source = include(source, "base/memory/raw_ptr.h", "base/task/sequenced_task_runner.h")
        # Both arguments stay required, so a C-string tag never selects this overload.
        source = once(source, '  KeychainKeyProvider();',
                      '  KeychainKeyProvider();\n'
                      '  KeychainKeyProvider(bool allow_create,\n'
                      '      scoped_refptr<base::SequencedTaskRunner> task_runner);')
        source = once(source, '  raw_ptr<crypto::apple::KeychainV2> keychain_for_testing_ = nullptr;',
                      '  const bool allow_create_ = true;\n'
                      '  scoped_refptr<base::SequencedTaskRunner> task_runner_;\n'
                      '  raw_ptr<crypto::apple::KeychainV2> keychain_for_testing_ = nullptr;')
        return source
    if path == "components/os_crypt/async/browser/keychain_key_provider.mm":
        source = include(source, "base/apple/osstatus_logging.h", "base/check.h")
        source = once(source, '    crypto::apple::KeychainV2* keychain_for_testing) {',
                      '    crypto::apple::KeychainV2* keychain_for_testing, bool allow_create) {')
        source = once(source, 'keychain_password.GetPassword();',
                      'keychain_password.GetPassword(allow_create);')
        source = once(source, 'KeychainKeyProvider::KeychainKeyProvider()\n'
                      '    : KeychainKeyProvider(kDefaultKeyTag, kDefaultSalt) {}',
                      'KeychainKeyProvider::KeychainKeyProvider()\n'
                      '    : KeychainKeyProvider(kDefaultKeyTag, kDefaultSalt) {}\n\n'
                      'KeychainKeyProvider::KeychainKeyProvider(bool allow_create,\n'
                      '    scoped_refptr<base::SequencedTaskRunner> task_runner)\n'
                      '    : allow_create_(allow_create), task_runner_(std::move(task_runner)),\n'
                      '      key_tag_(kDefaultKeyTag), pbkdf2_salt_(base::ToVector(kDefaultSalt)) {}')
        return once(source,
                    '  base::ThreadPool::PostTaskAndReplyWithResult(\n'
                    '      FROM_HERE, {base::TaskPriority::USER_BLOCKING, base::MayBlock()},\n'
                    '      base::BindOnce(&GetKeyTask, crypto::SubtlePassKey{}, pbkdf2_salt_,\n'
                    '                     keychain_for_testing_),\n'
                    '      base::BindOnce(std::move(callback), key_tag_));',
                    '  auto task = base::BindOnce(&GetKeyTask, crypto::SubtlePassKey{},\n'
                    '                             pbkdf2_salt_, keychain_for_testing_,\n'
                    '                             allow_create_);\n'
                    '  auto reply = base::BindOnce(std::move(callback), key_tag_);\n'
                    '  if (task_runner_) {\n'
                    '    CHECK(task_runner_->PostTaskAndReplyWithResult(\n'
                    '        FROM_HERE, std::move(task), std::move(reply)));\n'
                    '  } else {\n'
                    '    base::ThreadPool::PostTaskAndReplyWithResult(\n'
                    '        FROM_HERE, {base::TaskPriority::USER_BLOCKING, base::MayBlock()},\n'
                    '        std::move(task), std::move(reply));\n'
                    '  }')
    if path == "services/preferences/tracked/pref_hash_calculator.cc":
        before = "  return base::Base64Encode(*encrypted_bytes);"
        if source.count(before) != 2:
            raise ValueError("Unexpected encrypted preference Base64 callers")
        return source.replace(before,
                              "  return base::Base64EncodeEarlyStartup(*encrypted_bytes);")
    if path.endswith("/cm_browser_config.h"):
        source = include(source, "url/gurl.h", "chrome/common/cm_profile_crypto_config.h")
        return once(source, "struct Configuration {\n", "struct Configuration {\n"
                    "  ProfileEncryption encryption;\n  std::optional<ProfileRekey> rekey;\n")
    if path.endswith("/cm_browser_config.cc"):
        source = once(source, "std::optional<Configuration> ParseConfiguration(std::string_view json) {",
                      "static std::optional<Configuration> ParsePlainConfiguration(std::string_view json) {")
        return once(source, "bool CompleteConfiguration(Configuration& configuration) {",
                    "std::optional<Configuration> ParseConfiguration(std::string_view json) {\n"
                    "  return ParseEncryptedConfiguration(json, ParsePlainConfiguration);\n}\n\n"
                    "bool CompleteConfiguration(Configuration& configuration) {")
    if path.endswith("/cm_browser_config_test.cc"):
        return once(source, '  object.Set("v", 1);',
                    '  base::DictValue encryption;\n  encryption.Set("version", 0);\n'
                    '  object.Set("encryption", std::move(encryption));\n'
                    '  object.Set("v", 1);')
    if path.endswith("/cm_browser_devtools_wire_test.cc"):
        return once(source, '  std::string frame;\n  base::JSONWriter::Write(object, &frame);',
                    '  object.Set("encryption", base::DictValue().Set("version", 0));\n'
                    '  std::string frame;\n  base::JSONWriter::Write(object, &frame);')
    if path.endswith("/cm_browser_mode.h"):
        source = include(source, "url/gurl.h", "chrome/common/cm_profile_crypto_config.h")
        return once(source, "bool IsManaged();", "bool IsManaged();\n"
                    "const Configuration& ProfileConfiguration();\n"
                    "int ProfileEncryptionVersion();\n"
                    "ProfileKey TakeProfileEncryptionKey();\n"
                    "bool WriteProfileControl(std::string_view frame);")
    if path.endswith("/cm_browser_mode.cc"):
        source = include(source, "chrome/common/cm_browser_config.h", "crypto/secure_util.h")
        source = once(source, "std::fill(frame->begin(), frame->end(), '\\0');",
                      "crypto::SecureZeroBuffer(base::as_writable_byte_span(*frame));")
        return once(source, "bool IsManaged() {", "const Configuration& ProfileConfiguration() {\n"
                    "  CHECK(IsManaged());\n  return *GetState().configuration;\n}\n\n"
                    "int ProfileEncryptionVersion() { return ProfileConfiguration().encryption.version; }\n\n"
                    "ProfileKey TakeProfileEncryptionKey() {\n  CHECK_EQ(ProfileEncryptionVersion(), 1);\n"
                    "  return std::move(GetState().configuration->encryption.key);\n}\n\n"
                    "bool WriteProfileControl(std::string_view frame) {\n"
                    "  base::AutoLock lock(GetState().endpoints_lock);\n"
                    "  return GetState().control.is_valid() &&\n"
                    "      WriteControlFrame(GetState().control, frame, base::Seconds(5));\n}\n\n"
                    "bool IsManaged() {")
    if path.endswith("/chrome_main_delegate.cc"):
        source = include(source, "chrome/common/cm_browser_mode.h", "chrome/common/cm_profile_crypto_entry.h")
        return once(source, "  // Schedule the cleanup of persistent histogram files.",
                    "  if (cm_browser::IsManaged()) {\n"
                    "    if (auto result = cm_browser::RunProfilePreflight()) { return *result; }\n  }\n"
                    "  // Schedule the cleanup of persistent histogram files.")
    if path.endswith("/browser_process_impl.cc"):
        source = include(source, "chrome/browser/browser_process_impl.h", "chrome/common/cm_profile_key_provider.h")
        source = include(source, "chrome/browser/browser_process_impl.h", "chrome/common/cm_browser_mode.h")
        source = once(source, "#if BUILDFLAG(IS_MAC)\n  if (base::FeatureList::IsEnabled(features::kUseKeychainKeyProvider)) {",
                      "#if BUILDFLAG(IS_MAC)\n  if (cm_browser::ConfigureProfileProviders(providers)) {\n"
                      "  } else if (base::FeatureList::IsEnabled(features::kUseKeychainKeyProvider)) {")
        # Upstream keys a non-default user data directory separately ("v11") and
        # makes "v10" unreadable there. Every account profile is non-default, so
        # that would drop the sign-ins an account saved under the shared key.
        return once(source, "    if (!base::FeatureList::IsEnabled(\n"
                    "            features::kKeychainKeyProviderUserDataDirProtection) ||",
                    "    if (cm_browser::IsManaged() ||\n"
                    "        !base::FeatureList::IsEnabled(\n"
                    "            features::kKeychainKeyProviderUserDataDirProtection) ||")
    if path.endswith("/profile_impl.cc"):
        source = include(source, "chrome/browser/profiles/profile_impl.h", "chrome/common/cm_browser_mode.h")
        return once(source, "bool ProfileImpl::ShouldRestoreOldSessionCookies() {\n",
                    "bool ProfileImpl::ShouldRestoreOldSessionCookies() {\n"
                    "  if (cm_browser::IsManaged()) {\n"
                    "    return true;\n  }\n")
    if path.endswith("/profile_network_context_service.cc"):
        source = include(source, "chrome/browser/net/profile_network_context_service.h",
                         "chrome/common/cm_browser_mode.h")
        return once(source,
                    "      network_context_params->persist_session_cookies = false;\n    }\n",
                    "      network_context_params->persist_session_cookies = false;\n    }\n"
                    "    if (cm_browser::IsManaged()) {\n"
                    "      network_context_params->restore_old_session_cookies = true;\n"
                    "      network_context_params->persist_session_cookies = true;\n    }\n")
    if path.endswith("/cm_browser_control.cc"):
        source = include(source, "chrome/browser/profiles/profile.h", "chrome/browser/sessions/session_data_service.h")
        source = include(source, "chrome/browser/profiles/profile.h", "chrome/browser/sessions/session_data_service_factory.h")
        source = once(source, "  CHECK(profile);", "  CHECK(profile);\n"
                    "  if (auto* data = SessionDataServiceFactory::GetForProfile(profile)) {\n"
                    "    data->SetForceKeepSessionState();\n  }\n")
        return once(source, "    std::vector<content::StoragePartition*> partitions;",
                    "    profile->SaveSessionState();\n"
                    "    if (auto* data = SessionDataServiceFactory::GetForProfile(profile)) {\n"
                    "      data->SetForceKeepSessionState();\n    }\n"
                    "    std::vector<content::StoragePartition*> partitions;")
    if path == "chrome/common/BUILD.gn":
        names = [p.removeprefix("chrome/common/") for p in ADDITIONS if "_unittest." not in p]
        anchor = '    "cm_browser_config.cc",'
        if source.count(anchor) != 2:
            raise ValueError("Unexpected bootstrap production/test source lists")
        source = source.replace(anchor,
                      ''.join('    "' + p + '",\n' for p in names) + anchor, 1)
        at = source.index('test("cm_browser_bootstrap_unittests")')
        prefix, tests = source[:at], source[at:]
        tests = tests.replace('  deps = [', '  deps = [\n    "//crypto",', 1)
        source = prefix + tests
        source = once(source, '    "cm_browser_config_test.cc",',
                      '    "cm_profile_crypto_config.cc",\n    "cm_browser_config_test.cc",')
        anchor = '    "//base:base_static",'
        source = once(source, anchor, '    "//components/os_crypt/async/browser",\n'
                      '    "//components/os_crypt/async/browser:keychain_key_provider",\n'
                      '    "//components/os_crypt/async/common",\n'
                      '    "//crypto",\n    "//services/preferences/tracked",\n'
                      '    "//third_party/leveldatabase",\n'
                      '    "//third_party/sqlite",\n' + anchor)
        return source + '''
test("cm_profile_crypto_unittests") {
  sources = [ "cm_profile_crypto_unittest.cc", "cm_profile_crypto_pref_consumer_unittest.cc", "cm_profile_crypto_keychain_unittest.mm", "cm_profile_crypto_guard_unittest.cc" ]
  deps = [
    ":common",
    "//base",
    "//base/test:run_all_unittests",
    "//base/test:test_support",
    "//components/os_crypt/async/browser",
    "//components/os_crypt/async/common",
    "//components/sessions",
    "//crypto",
    "//crypto:mock_apple_keychain",
    "//components/os_crypt/common:keychain_password_mac",
    "//services/preferences/tracked",
    "//testing/gtest",
    "//third_party/leveldatabase",
    "//third_party/sqlite",
  ]
}
'''
    raise ValueError("Unknown account-crypto path: " + path)
