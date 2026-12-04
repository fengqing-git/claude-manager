"""Windows account-key maintenance without changing the published Mac recipe."""

from pathlib import Path

from . import patch

HERE = Path(__file__).resolve().parent
COMMON = "chrome/common/"
ADDITIONS = {COMMON + name: HERE / name for name in (
    "cm_profile_crypto_dpapi_win.h", "cm_profile_crypto_dpapi_win.cc",
    "cm_profile_crypto_io_win.cc", "cm_profile_crypto_readonly_sql_win.cc",
    "cm_profile_crypto_windows_unittest.cc",
)}
MAIN = "chrome/browser/chrome_browser_main_win.cc"
MAC_ONLY = {p for p in patch.PATHS if "keychain" in p}
SHARED = tuple(p for p in patch.PATHS if p not in MAC_ONLY)
# The POSIX sources and tests never reach a Windows tree.
EXCLUDED = tuple(p for p in patch.ADDITIONS if p.endswith(
    ("_io.cc", "_readonly_sql.cc", "_guard_unittest.cc", "_keychain_unittest.mm")))
PORTABLE = tuple(p for p in patch.ADDITIONS if p.endswith(".cc") and p not in EXCLUDED)
PATHS = SHARED + PORTABLE + (MAIN,)
PRESERVE_FORMATTING = patch.PRESERVE_FORMATTING
# Chromium's Windows v10 values are AES-GCM: prefix, 96-bit nonce and 128-bit tag.
GCM_SHAPE = 'Ciphertext(value) && value.size() >= 31'


def once(source, before, after):
    return patch.once(source, before, after)


def app_bound(source, before):
    """Hardware- and elevation-bound values refuse the copy with their own code."""
    indent = before[:len(before) - len(before.lstrip())]
    return once(source, before, indent + 'if (value.starts_with("v20")) { return result.Fail("device_bound_data"); }\n' + before)


def apply(path, source):
    if path == MAIN:
        return once(source, """  bool os_crypt_init = os_crypt_async::Init(local_state);
  // TODO(crbug.com/574803658): CHECK-exclusion: Convert to a CHECK once we are
  // confident it won't be triggered.
  DCHECK(os_crypt_init);
""", """  // An account-key profile keeps every value under cm1, so it must not gain a
  // machine-bound key that a later copy would have to carry or discard.
  if (!cm_browser::IsManaged() || cm_browser::ProfileEncryptionVersion() != 1) {
    bool os_crypt_init = os_crypt_async::Init(local_state);
    DCHECK(os_crypt_init);
  }
""")
    if path == COMMON + "BUILD.gn":
        source = patch.apply(path, source)
        source = source.replace('    "cm_profile_crypto_io.cc",',
                                '    "cm_profile_crypto_io_win.cc",\n'
                                '    "cm_profile_crypto_dpapi_win.cc",\n'
                                '    "cm_profile_crypto_dpapi_win.h",')
        source = source.replace('    "cm_profile_crypto_readonly_sql.cc",',
                                '    "cm_profile_crypto_readonly_sql_win.cc",')
        source = source.replace('    "//components/os_crypt/async/browser:keychain_key_provider",\n', '')
        source = once(source, '    libs = [ "wintrust.lib", "mincore.lib" ]',
                      '    libs = [ "wintrust.lib", "mincore.lib", "crypt32.lib", "advapi32.lib" ]')
        source = source.replace('    "//crypto:mock_apple_keychain",\n', '')
        source = source.replace('    "//components/os_crypt/common:keychain_password_mac",\n', '')
        source = once(source, '"cm_profile_crypto_keychain_unittest.mm", "cm_profile_crypto_guard_unittest.cc"',
                      '"cm_profile_crypto_windows_unittest.cc"')
        source = once(source, 'test("cm_profile_crypto_unittests") {',
                      'test("cm_profile_crypto_unittests") {\n  libs = [ "crypt32.lib", "advapi32.lib" ]')
        return source
    if path == "chrome/browser/browser_process_impl.cc":
        source = patch.include(source, "chrome/browser/browser_process_impl.h",
                               COMMON + "cm_profile_key_provider.h")
        source = once(source, '  if (additional_provider_for_test_) {',
                      '  if (cm_browser::ConfigureProfileProviders(providers)) {\n'
                      '  } else {\n  if (additional_provider_for_test_) {')
        return once(source, '  os_crypt_async_ =\n', '  }\n\n  os_crypt_async_ =\n')
    if path == "services/preferences/tracked/pref_hash_calculator.cc":
        # Preflight runs before FeatureList registration, where reading a feature
        # crashes. This feature is on by default, so the rejection stays on there.
        return once(patch.apply(path, source),
                    "  if (base::FeatureList::IsEnabled(tracked::kRejectWeakCiphertext) &&\n",
                    "  if ((!base::FeatureList::GetInstance() ||\n"
                    "       base::FeatureList::IsEnabled(tracked::kRejectWeakCiphertext)) &&\n")
    if path in SHARED:
        return patch.apply(path, source)
    if path not in PORTABLE:
        raise ValueError("Unknown Windows account-crypto path: " + path)
    if path.endswith("cm_profile_crypto_entry.cc"):
        source = once(source, '#include "components/os_crypt/async/browser/keychain_key_provider.h"',
                      '#include "chrome/common/cm_profile_crypto_dpapi_win.h"')
        source = once(source, 'Encryptor(const ProfileEncryption& spec)',
                      'Encryptor(const ProfileEncryption& spec, const base::FilePath& root)')
        source = once(source, '[](int version, ProfileKey key, scoped_refptr<base::SingleThreadTaskRunner> runner)',
                      '[](int version, ProfileKey key, base::FilePath root, scoped_refptr<base::SingleThreadTaskRunner>)')
        source = once(source, 'std::make_unique<os_crypt_async::KeychainKeyProvider>(\n              false, std::move(runner))',
                      'ExistingDpapiProfileKey(root)')
        source = once(source, '}, spec.version, std::move(key))', '}, spec.version, std::move(key), root)')
        source = once(source, 'Encryptor(config.encryption)', 'Encryptor(config.encryption, root)')
        source = once(source, 'Encryptor(target_spec)', 'Encryptor(target_spec, root)')
    if path.endswith("cm_profile_crypto_marker.cc"):
        source = once(source, '#include <sys/stat.h>\n', '')
        source = once(source, '  struct stat info;\n  return !lstat(path.value().c_str(), &info) && info.st_size == 4 * 1024 * 1024;',
                      '  auto size = base::GetFileSize(path);\n  return size && *size == 4 * 1024 * 1024;')
    # FileEnumerator never follows reparse points on Windows, and SHOW_SYM_LINKS is POSIX-only.
    source = source.replace(' |\n      base::FileEnumerator::SHOW_SYM_LINKS', '')
    source = source.replace(' | base::FileEnumerator::SHOW_SYM_LINKS', '')
    if path.endswith(("cm_profile_crypto_paths.cc", "cm_profile_crypto_guard.cc")):
        source = once(source, '  auto parts = relative.GetComponents();',
                      '  std::vector<std::string> parts;\n'
                      '  for (const auto& part : relative.GetComponents()) {\n'
                      '    parts.push_back(base::FilePath(part).AsUTF8Unsafe());\n  }')
    if path.endswith("cm_profile_crypto_files.cc"):
        # FLAG_NO_FOLLOW is POSIX-only; Files() already refused reparse points.
        source = once(source, 'base::File::FLAG_OPEN | base::File::FLAG_READ | base::File::FLAG_NO_FOLLOW',
                      'base::File::FLAG_OPEN | base::File::FLAG_READ')
        source = once(source, '  if (!RewritePreferences(*dict, old_device, new_device, source, target, result)) { return false; }\n',
                      '  if (!RewritePreferences(*dict, old_device, new_device, source, target, result)) { return false; }\n'
                      '  // Account keys replace the machine key; a copy must not carry its wrapped form.\n'
                      '  if (path.BaseName().value() == "Local State") { dict->Remove("os_crypt"); }\n')
    if path.endswith("cm_profile_crypto_sql.cc"):
        source = once(source, """        const bool shaped = (value.starts_with("cm1") && value.size() >= 31) ||
            (value.starts_with("v10") && value.size() >= 19 && (value.size() - 3) % 16 == 0);
""", "        const bool shaped = " + GCM_SHAPE + ";\n")
        source = app_bound(source, "      auto encrypted = Reencrypt(value, source, target);\n")
        source = once(source, "      if (!clear.empty() || !Ciphertext(cipher) || cipher.size() > kMaxValue) {\n",
                      '      if (cipher.starts_with("v20")) {\n'
                      '        device_bound.push_back(sqlite3_column_int64(rows.get(), 0));\n'
                      '        result.LeaveOut("app_bound_cookie", domain);\n'
                      '        continue;\n'
                      '      }\n'
                      "      if (!clear.empty() || !Ciphertext(cipher) || cipher.size() > kMaxValue) {\n")
    if path.endswith("cm_profile_crypto_leveldb.cc"):
        source = once(source, """      if ((value.starts_with("cm1") && value.size() >= 31) ||
          (value.starts_with("v10") && value.size() >= 19 && (value.size() - 3) % 16 == 0)) {
""", "      if (" + GCM_SHAPE + ") {\n")
        source = app_bound(source, "    auto encrypted = Reencrypt(value, *source, *target);\n")
    if path.endswith("cm_profile_crypto_prefs.cc"):
        source = once(source, "      auto encrypted = Reencrypt(decoded, source, target);\n",
                      '      if (decoded.starts_with("v20")) { return result.Fail("device_bound_data"); }\n'
                      "      auto encrypted = Reencrypt(decoded, source, target);\n")
    if path.endswith("cm_profile_crypto_unittest.cc"):
        return _tests(source)
    return source.replace('.value()', '.AsUTF8Unsafe()')


def _test(source, name, replacement):
    begin = source.index('TEST_F(CmProfileCrypto, ' + name + ') {')
    end = source.index('\n}', begin) + 2
    return source[:begin] + replacement + source[end:]


def _tests(source):
    source = once(source, '#include <unistd.h>', '#include <windows.h>')
    source = once(source, 'ASSERT_TRUE(base::SetPosixFilePermissions(Root(), 0700));',
                  'ASSERT_TRUE(SafeRoot(Root()));')
    source = source.replace('std::array<uint8_t, 16> key{};', 'std::array<uint8_t, 32> key{};')
    source = source.replace('kAES128CBC', 'kAES256GCM')
    source = _test(source, 'RejectsSymlinkAndHardLinkedProfileInputs', '''TEST_F(CmProfileCrypto, RejectsHardLinkedProfileInputs) {
  auto file = Write("Default/Preferences", "{}");
  auto alias = Root().AppendASCII("hardlink");
  ASSERT_TRUE(CreateHardLinkW(alias.value().c_str(), file.value().c_str(), nullptr));
  EXPECT_FALSE(Files(Root()));
}''')
    source = _test(source, 'IgnoresOnlyExactRootSingletonArtifactsBeforeProfileLoad', '''TEST_F(CmProfileCrypto, ChecksFreshWindowsProfileBeforeProfileLoad) {
  ASSERT_TRUE(base::CreateDirectory(Root().AppendASCII("tmp")));
  EXPECT_TRUE(EmptyProfile(Root()));
  Write("cm-diagnostic-stderr.log", "own diagnostic");
  EXPECT_TRUE(EmptyProfile(Root()));
  Write("SingletonLock", "unrecognized Windows data");
  EXPECT_FALSE(EmptyProfile(Root()));
}''')
    # Win32 APIs use UTF-16; the remaining database interfaces use UTF-8.
    source = source.replace('alias.value().c_str(), file.value().c_str()',
                            'alias.WIN_NATIVE().c_str(), file.WIN_NATIVE().c_str()')
    return source.replace('.value()', '.AsUTF8Unsafe()').replace('.WIN_NATIVE()', '.value()')
