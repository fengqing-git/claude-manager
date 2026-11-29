"""Private child environment for official Rust and the already verified SDK."""

import os

from harness_context import OLD

LLVM = "D:/cmcg-a439552780d64d54/r/target/browser-engine/w/src/third_party/llvm-build/Release+Asserts/bin"


def child_environment(root):
    environment = dict(os.environ)
    denied = {
        "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS",
        "RUSTDOCFLAGS", "CARGO_ENCODED_RUSTDOCFLAGS", "RUSTC", "RUSTDOC", "RUSTFMT", "CARGO",
        "CLIPPY_DRIVER", "RUSTC_BOOTSTRAP", "RUSTUP_TOOLCHAIN", "RUST_LOG", "RUST_BACKTRACE",
        "CC", "CXX", "AR", "LD", "CFLAGS", "CPPFLAGS", "CXXFLAGS", "LDFLAGS", "LIB", "INCLUDE", "LIBPATH",
        "LINK", "_LINK_", "CL", "_CL_", "CARGO_MAKEFLAGS", "MAKEFLAGS", "MFLAGS", "NUM_JOBS",
        "RUST_TEST_THREADS", "RUST_TEST_NOCAPTURE", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY",
    }
    prefixes = ("CARGO_TARGET_", "CARGO_BUILD_", "CARGO_PROFILE_", "CARGO_REGISTRY_", "CARGO_REGISTRIES_", "RUSTUP_", "CM_")
    for key in list(environment):
        if key.upper() in denied or key.upper().startswith(prefixes):
            environment.pop(key)
    sdk = OLD / "windows-sdk"
    vc = OLD / "portable-toolchain/VC/Tools/MSVC/14.44.35207"
    binary = root / "rust/bin"
    environment.update({
        "RUSTC": str(binary / "rustc.exe"), "RUSTDOC": str(binary / "rustdoc.exe"),
        "RUSTFMT": str(binary / "rustfmt.exe"), "CARGO": str(binary / "cargo.exe"),
        "CLIPPY_DRIVER": str(binary / "clippy-driver.exe"), "CARGO_HOME": str(root / "cargo-home"),
        "CARGO_TARGET_DIR": str(root / "target"), "CARGO_BUILD_JOBS": "1", "CARGO_NET_OFFLINE": "true",
        "CARGO_TERM_COLOR": "never", "RUST_TEST_THREADS": "2", "RUST_BACKTRACE": "0",
        "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER": LLVM + "/lld-link.exe",
        "RUSTFLAGS": "-Clink-arg=/threads:2",
        "CC": LLVM + "/clang-cl.exe", "CXX": LLVM + "/clang-cl.exe", "AR": LLVM + "/llvm-lib.exe",
        "PATH": ";".join([str(binary), LLVM, "C:/Windows/System32", "C:/Windows"]),
        "LIB": ";".join(str(path) for path in (vc / "lib/x64", sdk / "Lib/10.0.28000.0/um/x64",
                                                sdk / "Lib/10.0.28000.0/ucrt/x64")),
        "INCLUDE": ";".join([str(vc / "include"), *[str(sdk / "Include/10.0.28000.0" / name)
                                                        for name in ("um", "shared", "ucrt", "winrt", "cppwinrt")]]),
        "LIBPATH": str(vc / "lib/x64"), "CM_USER_HOME": str(root / "state/user-home"),
        "CM_HOME": str(root / "state/manager-home"),
    })
    for key in ("TEMP", "TMP", "TMPDIR"):
        environment[key] = str(root / "tmp")
    return environment
