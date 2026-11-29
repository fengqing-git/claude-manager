"""Carry an optional deny-only epoch across service-worker network fallback."""

PATHS = (
    "services/network/public/cpp/resource_request.h",
    "services/network/public/cpp/resource_request.cc",
    "services/network/public/cpp/url_request_mojom_traits.h",
    "services/network/public/cpp/url_request_mojom_traits.cc",
    "services/network/public/cpp/url_request_mojom_traits_unittest.cc",
    "services/network/public/mojom/url_request.mojom",
    "services/network/url_loader.cc",
    "services/network/prefetch_matches.cc",
)


def apply(path, source, once):
    if path.endswith("/resource_request.h"):
        return once(source, "  std::string method = net::HttpRequestHeaders::kGetMethod;",
                    "  std::optional<uint32_t> cm_local_revision;\n"
                    "  std::string method = net::HttpRequestHeaders::kGetMethod;")
    if path.endswith("/resource_request.cc"):
        return once(source, "  return method == request.method && url == request.url &&",
                    "  return cm_local_revision == request.cm_local_revision &&\n"
                    "         method == request.method && url == request.url &&")
    if path.endswith("/url_request.mojom"):
        start = source.index("struct URLRequest {\n")
        end = source.index("\n};", start)
        before = source[start:end]
        return once(source, before, before + "\n\n  uint32? cm_local_revision;")
    if path.endswith("/prefetch_matches.cc"):
        return once(source, "  DO_FIELD(method) __VA_ARGS__",
                    "  DO_FIELD(cm_local_revision) __VA_ARGS__                        \\\n"
                    "  DO_FIELD(method) __VA_ARGS__")
    if path.endswith("/url_request_mojom_traits.h"):
        return once(source, "  static const std::string& method(const network::ResourceRequest& request) {",
                    "  static std::optional<uint32_t> cm_local_revision(\n"
                    "      const network::ResourceRequest& request) {\n"
                    "    return request.cm_local_revision;\n  }\n"
                    "  static const std::string& method(const network::ResourceRequest& request) {")
    if path.endswith("/url_request_mojom_traits.cc"):
        source = once(source, '#include "services/network/public/cpp/url_request_mojom_traits.h"',
                      '#include "services/network/public/cpp/url_request_mojom_traits.h"\n'
                      '#include "net/base/cm_local_service_policy.h"')
        return once(source, "  if (!data.ReadSiteForCookies(&out->site_for_cookies) ||",
                    "  out->cm_local_revision = data.cm_local_revision();\n"
                    "  if (out->cm_local_revision &&\n"
                    "      net::cm_local_services::ClassifyHost(out->url.host()) !=\n"
                    "          net::cm_local_services::HostKind::kExternal &&\n"
                    "      (*out->cm_local_revision == 0 || *out->cm_local_revision > 2147483647u)) {\n"
                    "    return false;\n  }\n"
                    "  if (!data.ReadSiteForCookies(&out->site_for_cookies) ||")
    if path.endswith("/url_loader.cc"):
        source = once(source, "  url_request_ = url_request_context_->CreateRequest(\n",
                      "  const bool cm_revision_mismatch = cm_local_revision_ != 0 &&\n"
                      "      request.cm_local_revision &&\n"
                      "      (*request.cm_local_revision == 0 ||\n"
                      "       *request.cm_local_revision > 2147483647u ||\n"
                      "       *request.cm_local_revision != cm_local_revision_);\n"
                      "  url_request_ = url_request_context_->CreateRequest(\n")
        return once(source, "  // Resolve elements from request_body and prepare upload data.\n",
                    "  if (cm_revision_mismatch) {\n"
                    "    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(\n"
                    "        FROM_HERE, base::BindOnce(&URLLoader::NotifyCompleted,\n"
                    "            weak_ptr_factory_.GetWeakPtr(), net::ERR_NETWORK_ACCESS_DENIED));\n"
                    "    return;\n  }\n"
                    "  // Resolve elements from request_body and prepare upload data.\n")
    if path.endswith("/url_request_mojom_traits_unittest.cc"):
        marker = "namespace network {\n"
        tests = '''
TEST(URLRequestMojomTraitsTest, CmLocalDenyOnlyRevisionRoundTripAndCopy) {
  ResourceRequest input;
  input.url = GURL("http://localhost:3000/");
  input.cm_local_revision = 7;
  ResourceRequest copied(input);
  EXPECT_EQ(copied.cm_local_revision, input.cm_local_revision);
  EXPECT_TRUE(input.EqualsForTesting(copied));
  ResourceRequest output;
  ASSERT_TRUE(mojo::test::SerializeAndDeserialize<mojom::URLRequest>(input, output));
  EXPECT_TRUE(input.EqualsForTesting(output));
  output.cm_local_revision = 8;
  EXPECT_FALSE(input.EqualsForTesting(output));
}

TEST(URLRequestMojomTraitsTest, CmLocalWireCannotUseZeroOrOverflowAsAnException) {
  for (uint32_t invalid : {0u, 2147483648u, 4294967295u}) {
    ResourceRequest input;
    input.url = GURL("http://host.cm.localhost:3000/");
    input.cm_local_revision = invalid;
    ResourceRequest output;
    EXPECT_FALSE(mojo::test::SerializeAndDeserialize<mojom::URLRequest>(input, output));
    input.url = GURL("https://external.invalid/");
    EXPECT_TRUE(mojo::test::SerializeAndDeserialize<mojom::URLRequest>(input, output));
  }
}
'''
        return once(source, marker, marker + tests)
    raise ValueError("Unknown fallback revision source: " + path)
