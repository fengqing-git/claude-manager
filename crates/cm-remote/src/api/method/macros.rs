//! The macro that makes the method table's types from its one list.

macro_rules! methods {
    ($(
        $(#[doc = $doc:literal])*
        $variant:ident = $name:literal: $request:ty => $response:ty,
            needs $capabilities:expr, counts $rates:expr;
    )*) => {
        /// A method a phone calls on its computer.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Method {
            $($(#[doc = $doc])* $variant,)*
        }

        impl Method {
            pub const ALL: &[Method] = &[$(Method::$variant,)*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Method::$variant => $name,)*
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Method::$variant),)*
                    _ => None,
                }
            }

            /// What every call needs, whatever its body; [`ApiRequest::capabilities`] may add.
            pub fn capabilities(self) -> &'static [PhoneCapability] {
                match self {
                    $(Method::$variant => $capabilities,)*
                }
            }

            /// What every call counts against; [`ApiRequest::rate_classes`] may add.
            pub fn rate_classes(self) -> &'static [RateClass] {
                match self {
                    $(Method::$variant => $rates,)*
                }
            }
        }

        /// A request, one variant per [`Method`]. Its `Debug` output names only the method.
        #[derive(Clone, PartialEq, Eq)]
        pub enum ApiRequest {
            $($variant($request),)*
        }

        /// A response, one variant per [`Method`]. Its `Debug` output names only the method.
        #[derive(Clone, PartialEq, Eq)]
        pub enum ApiResponse {
            $($variant($response),)*
        }

        impl fmt::Debug for ApiRequest {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    $(Self::$variant(_) => {
                        formatter.write_str(concat!("ApiRequest::", stringify!($variant), "(..)"))
                    })*
                }
            }
        }

        impl fmt::Debug for ApiResponse {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    $(Self::$variant(_) => {
                        formatter.write_str(concat!("ApiResponse::", stringify!($variant), "(..)"))
                    })*
                }
            }
        }

        impl ApiRequest {
            pub fn method(&self) -> Method {
                match self {
                    $(Self::$variant(_) => Method::$variant,)*
                }
            }

            pub fn encode(&self) -> Result<Body, EncodeError> {
                match self {
                    $(Self::$variant(request) => codec::encode(request),)*
                }
            }

            /// Reads a phone's request as the computer does: strictly, as for a session given
            /// nothing beyond the first version.
            pub fn decode(method: Method, body: &[u8]) -> Result<Self, DecodeError> {
                Self::decode_granted(method, body, &Granted::none())
            }

            /// Reads a phone's request as the computer does for a session `computer.get` gave
            /// `granted`.
            pub fn decode_granted(
                method: Method,
                body: &[u8],
                granted: &Granted,
            ) -> Result<Self, DecodeError> {
                match method {
                    $(Method::$variant => {
                        <$request as PhoneRequest>::parse_granted(body, granted)
                            .map(Self::$variant)
                    })*
                }
            }
        }

        impl ApiResponse {
            pub fn method(&self) -> Method {
                match self {
                    $(Self::$variant(_) => Method::$variant,)*
                }
            }

            pub fn encode(&self) -> Result<Body, EncodeError> {
                match self {
                    $(Self::$variant(response) => codec::encode(response),)*
                }
            }

            /// Reads the computer's answer as the phone does: unknown fields and kinds are
            /// left aside.
            pub fn decode(method: Method, body: &[u8]) -> Result<Self, serde_json::Error> {
                match method {
                    $(Method::$variant => serde_json::from_slice(body).map(Self::$variant),)*
                }
            }
        }

        $(
            impl Call for $request {
                const METHOD: Method = Method::$variant;
                type Response = $response;

                fn into_request(self) -> ApiRequest {
                    ApiRequest::$variant(self)
                }

                fn from_response(response: ApiResponse) -> Option<$response> {
                    match response {
                        ApiResponse::$variant(response) => Some(response),
                        _ => None,
                    }
                }
            }
        )*
    };
}
