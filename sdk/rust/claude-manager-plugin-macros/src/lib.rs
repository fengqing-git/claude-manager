//! `#[plugin::start]`, re-exported by `claude-manager-plugin`: makes an `async fn` the start of a
//! plugin of kind `app`, with nothing to do when it stops or when its pages send it messages.

use proc_macro::{Delimiter, TokenStream, TokenTree};

#[proc_macro_attribute]
pub fn start(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return error("`#[plugin::start]` takes no arguments");
    }
    let Some((is_async, name, takes_config)) = signature(item.clone()) else {
        return error("`#[plugin::start]` goes on a function");
    };
    if !is_async {
        return error("`#[plugin::start]` goes on an `async fn`");
    }
    let call = if takes_config {
        format!("{name}(config)")
    } else {
        format!("{{ let _ = config; {name}() }}")
    };
    let glue = format!(
        "const _: () = {{
            struct __ClaudeManagerPlugin;
            impl ::claude_manager_plugin::Plugin for __ClaudeManagerPlugin {{
                async fn start(
                    config: ::claude_manager_plugin::Config,
                ) -> ::claude_manager_plugin::Result<()> {{
                    {call}.await
                }}
            }}
            ::claude_manager_plugin::export_app!(__ClaudeManagerPlugin);
        }};"
    );
    let mut out = item;
    out.extend(glue.parse::<TokenStream>().expect("the glue is valid Rust"));
    out
}

/// Whether the function is `async`, its name, and whether it takes an argument.
fn signature(item: TokenStream) -> Option<(bool, String, bool)> {
    let mut is_async = false;
    let mut tokens = item.into_iter();
    while let Some(token) = tokens.next() {
        let TokenTree::Ident(ident) = token else {
            continue;
        };
        match ident.to_string().as_str() {
            "async" => is_async = true,
            "fn" => {
                let name = tokens.next()?.to_string();
                let takes_config = tokens.find_map(|token| match token {
                    TokenTree::Group(group) if group.delimiter() == Delimiter::Parenthesis => {
                        Some(!group.stream().is_empty())
                    }
                    _ => None,
                })?;
                return Some((is_async, name, takes_config));
            }
            _ => {}
        }
    }
    None
}

fn error(message: &str) -> TokenStream {
    format!("::core::compile_error!({message:?});")
        .parse()
        .expect("compile_error! is valid Rust")
}
