"""Disable public-key credentials and native passkey management on Windows.

Content rejects requests before discovery or UI and leaves password-only
requests intact. The FIDO API returns an unavailable implementation so password
settings cannot load webauthn.dll, enumerate or mutate host passkeys.
"""

AUTHENTICATOR = "content/browser/webauth/authenticator_common_impl.cc"
NATIVE_API = "device/fido/win/webauthn_api.cc"
PATHS = (AUTHENTICATOR, NATIVE_API)
MANAGED_SWITCH = "cm-browser-account-geolocation"
CONTROL_SWITCH = "cm-browser-control-handle"
CHECK = "IsCmBrowserWebAuthnDisabled()"

HELPER = f'''#if BUILDFLAG(IS_WIN)
bool {CHECK} {{
  const auto* command = base::CommandLine::ForCurrentProcess();
  return command->HasSwitch("{MANAGED_SWITCH}") ||
         command->HasSwitch("{CONTROL_SWITCH}");
}}
#endif

'''

UNAVAILABLE_API = '''#if BUILDFLAG(IS_WIN)
class CmUnavailableWinWebAuthnApi final : public WinWebAuthnApi {
 public:
  bool IsAvailable() override { return false; }
  bool SupportsSilentDiscovery() const override { return false; }
  HRESULT IsUserVerifyingPlatformAuthenticatorAvailable(BOOL* available) override {
    *available = FALSE;
    return E_NOTIMPL;
  }
  HRESULT AuthenticatorMakeCredential(
      HWND,
      PCWEBAUTHN_RP_ENTITY_INFORMATION,
      PCWEBAUTHN_USER_ENTITY_INFORMATION,
      PCWEBAUTHN_COSE_CREDENTIAL_PARAMETERS,
      PCWEBAUTHN_CLIENT_DATA,
      PCWEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS,
      PWEBAUTHN_CREDENTIAL_ATTESTATION* result) override {
    *result = nullptr;
    return E_NOTIMPL;
  }
  HRESULT AuthenticatorGetAssertion(
      HWND,
      LPCWSTR,
      PCWEBAUTHN_CLIENT_DATA,
      PCWEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS,
      PWEBAUTHN_ASSERTION* result) override {
    *result = nullptr;
    return E_NOTIMPL;
  }
  HRESULT CancelCurrentOperation(GUID*) override { return E_NOTIMPL; }
  HRESULT GetPlatformCredentialList(
      PCWEBAUTHN_GET_CREDENTIALS_OPTIONS,
      PWEBAUTHN_CREDENTIAL_DETAILS_LIST* result) override {
    *result = nullptr;
    return E_NOTIMPL;
  }
  HRESULT DeletePlatformCredential(base::span<const uint8_t>) override {
    return E_NOTIMPL;
  }
  PCWSTR GetErrorName(HRESULT) override { return L"NotSupportedError"; }
  void FreeCredentialAttestation(PWEBAUTHN_CREDENTIAL_ATTESTATION) override {}
  void FreeAssertion(PWEBAUTHN_ASSERTION) override {}
  void FreePlatformCredentialList(PWEBAUTHN_CREDENTIAL_DETAILS_LIST) override {}
  int Version() override { return 0; }
};
#endif

'''


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows WebAuthn anchor")
    return source.replace(before, after, 1)


def guard(source, anchor, body, condition=CHECK):
    return once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n" +
                "  if (" + condition + ") {\n" + body +
                "    return;\n  }\n#endif\n")


def apply(path, source):
    if path not in PATHS:
        raise ValueError("Unknown Windows WebAuthn source: " + path)
    if CHECK in source:
        raise ValueError("The Windows WebAuthn edit is already present")
    if path == NATIVE_API:
        source = once(source, '#include "base/compiler_specific.h"',
                      '#include "base/command_line.h"\n'
                      '#include "base/compiler_specific.h"')
        source = once(source, '#include "components/device_event_log/device_event_log.h"',
                      '#include "build/build_config.h"\n'
                      '#include "components/device_event_log/device_event_log.h"')
        source = once(source, "WinWebAuthnApi* g_api_override = nullptr;\n",
                      HELPER + UNAVAILABLE_API + "WinWebAuthnApi* g_api_override = nullptr;\n")
        anchor = "WinWebAuthnApi* WinWebAuthnApi::GetDefault() {\n"
        return once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n"
                    "  if (" + CHECK + ") {\n"
                    "    static base::NoDestructor<CmUnavailableWinWebAuthnApi> unavailable;\n"
                    "    return unavailable.get();\n  }\n#endif\n")
    source = once(source, '#if BUILDFLAG(IS_WIN)\n#include "base/strings/utf_string_conversions.h"',
                  '#if BUILDFLAG(IS_WIN)\n#include "base/command_line.h"\n'
                  '#include "base/strings/utf_string_conversions.h"')
    anchor = 'namespace {\n\nconst char kImmediateTimeoutWhileWaitingForUi[] ='
    source = once(source, anchor, 'namespace {\n\n' + HELPER +
                  'const char kImmediateTimeoutWhileWaitingForUi[] =')
    source = guard(source,
                   "void AuthenticatorCommonImpl::MakeCredential(\n"
                   "    url::Origin caller_origin,\n"
                   "    blink::mojom::PublicKeyCredentialCreationOptionsPtr options,\n"
                   "    blink::mojom::PaymentOptionsPtr payment_options,\n"
                   "    MakeCredentialCallback callback) {\n",
                   "    std::move(callback).Run(\n"
                   "        blink::mojom::AuthenticatorStatus::NOT_IMPLEMENTED, nullptr, nullptr);\n")
    source = guard(source,
                   "void AuthenticatorCommonImpl::GetCredential(\n"
                   "    url::Origin caller_origin,\n"
                   "    blink::mojom::GetCredentialOptionsPtr options,\n"
                   "    blink::mojom::PaymentOptionsPtr payment_options,\n"
                   "    GetCredentialCallback callback) {\n",
                   "    std::move(callback).Run(AuthenticatorImpl::MakeGetAssertionResponse(\n"
                   "        blink::mojom::AuthenticatorStatus::NOT_IMPLEMENTED, nullptr, nullptr));\n",
                   CHECK + " && options->public_key")
    source = guard(source,
                   "void AuthenticatorCommonImpl::GetClientCapabilities(\n"
                   "    url::Origin caller_origin,\n"
                   "    blink::mojom::Authenticator::GetClientCapabilitiesCallback callback) {\n",
                   "    std::vector<blink::mojom::WebAuthnClientCapabilityPtr> capabilities;\n"
                   "    for (const char* name : {client_capabilities::kRelatedOrigins,\n"
                   "                             client_capabilities::kConditionalCreate,\n"
                   "                             client_capabilities::kHybridTransport,\n"
                   "                             client_capabilities::kUserVerifyingPlatformAuthenticator,\n"
                   "                             client_capabilities::kConditionalGet,\n"
                   "                             client_capabilities::kImmediateGet,\n"
                   "                             client_capabilities::kAmbientGet,\n"
                   "                             client_capabilities::kPasskeyPlatformAuthenticator,\n"
                   "                             client_capabilities::kSignalAllAcceptedCredentials,\n"
                   "                             client_capabilities::kSignalCurrentUserDetails,\n"
                   "                             client_capabilities::kSignalUnknownCredential}) {\n"
                   "      capabilities.push_back(MakeCapability(name, false));\n"
                   "    }\n"
                   "    std::move(callback).Run(std::move(capabilities));\n")
    source = guard(source,
                   "void AuthenticatorCommonImpl::IsUvpaaAvailableInternal(\n"
                   "    url::Origin caller_origin,\n"
                   "    blink::mojom::Authenticator::\n"
                   "        IsUserVerifyingPlatformAuthenticatorAvailableCallback callback,\n"
                   "    bool is_get_client_capabilities_call) {\n",
                   "    std::move(callback).Run(false);\n")
    source = guard(source,
                   "void AuthenticatorCommonImpl::IsConditionalMediationAvailable(\n"
                   "    url::Origin caller_origin,\n"
                   "    blink::mojom::Authenticator::IsConditionalMediationAvailableCallback\n"
                   "        callback) {\n",
                   "    std::move(callback).Run(false);\n")
    source = guard(source,
                   "void AuthenticatorCommonImpl::Report(\n"
                   "    url::Origin caller_origin,\n"
                   "    blink::mojom::PublicKeyCredentialReportOptionsPtr options,\n"
                   "    blink::mojom::Authenticator::ReportCallback callback) {\n",
                   "    std::move(callback).Run(\n"
                   "        blink::mojom::AuthenticatorStatus::NOT_IMPLEMENTED, nullptr);\n")
    return source
