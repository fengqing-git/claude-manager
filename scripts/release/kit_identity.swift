// One code signing identity in and out of a keychain as PKCS #12, for scripts/release/kit.sh.
// The passphrase is the first line of standard input; it is never an argument, printed or
// written anywhere but into the encrypted PKCS #12 itself.
//
//   export <keychain> <certificate SHA-1> <out.p12> <out.cer>
//   import <keychain> <in.p12>        prints the SHA-1 of each imported certificate
import CryptoKit
import Foundation
import Security

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("kit_identity: \(message)\n".utf8))
    exit(1)
}

func status(_ code: OSStatus, _ what: String) {
    guard code != errSecSuccess else { return }
    let reason = SecCopyErrorMessageString(code, nil) as String? ?? "error \(code)"
    fail("\(what): \(reason)")
}

func passphrase() -> CFString {
    guard let line = readLine(strippingNewline: true), !line.isEmpty else {
        fail("no passphrase on standard input")
    }
    return line as CFString
}

func sha1(_ data: Data) -> String {
    Insecure.SHA1.hash(data: data).map { String(format: "%02x", $0) }.joined()
}

func keychain(_ path: String) -> SecKeychain {
    var keychain: SecKeychain?
    status(SecKeychainOpen(path, &keychain), "cannot open the keychain")
    guard let keychain else { fail("cannot open the keychain") }
    return keychain
}

// Creates <path> with mode 600; refuses to replace anything.
func writeNew(_ path: String, _ data: Data) {
    let fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
    guard fd >= 0 else { fail("cannot create \(path)") }
    let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    handle.write(data)
}

func exportIdentity(_ keychainPath: String, _ wanted: String, _ p12Path: String, _ cerPath: String) {
    let secret = passphrase()
    let query: [String: Any] = [
        kSecClass as String: kSecClassIdentity,
        kSecMatchSearchList as String: [keychain(keychainPath)],
        kSecMatchLimit as String: kSecMatchLimitAll,
        kSecReturnRef as String: true,
    ]
    var found: CFTypeRef?
    status(SecItemCopyMatching(query as CFDictionary, &found), "no identity in the keychain")
    let identities = (found as? [SecIdentity]) ?? []
    var matches: [(SecIdentity, Data)] = []
    for identity in identities {
        var certificate: SecCertificate?
        guard SecIdentityCopyCertificate(identity, &certificate) == errSecSuccess,
              let certificate else { continue }
        let der = SecCertificateCopyData(certificate) as Data
        if sha1(der) == wanted.lowercased() { matches.append((identity, der)) }
    }
    guard matches.count == 1, let (identity, der) = matches.first else {
        fail("the keychain has no identity (certificate with its private key) with SHA-1 \(wanted)")
    }
    var parameters = SecItemImportExportKeyParameters()
    parameters.version = UInt32(SEC_KEY_IMPORT_EXPORT_PARAMS_VERSION)
    parameters.passphrase = Unmanaged.passRetained(secret as AnyObject)
    var exported: CFData?
    status(SecItemExport(identity, .formatPKCS12, [], &parameters, &exported),
           "could not export the identity")
    guard let exported else { fail("could not export the identity") }
    writeNew(p12Path, exported as Data)
    writeNew(cerPath, der)
}

func importIdentity(_ keychainPath: String, _ p12Path: String) {
    let secret = passphrase()
    guard let data = FileManager.default.contents(atPath: p12Path) else {
        fail("cannot read \(p12Path)")
    }
    // codesign may use the key; macOS still asks once (「永遠允許」) unless the keychain's
    // partition list already lets Apple's tools in.
    var codesign: SecTrustedApplication?
    status(SecTrustedApplicationCreateFromPath("/usr/bin/codesign", &codesign),
           "cannot name codesign as a trusted application")
    var access: SecAccess?
    status(SecAccessCreate("Claude Manager release signing" as CFString,
                           [codesign!] as CFArray, &access), "cannot create the key's access")
    var parameters = SecItemImportExportKeyParameters()
    parameters.version = UInt32(SEC_KEY_IMPORT_EXPORT_PARAMS_VERSION)
    parameters.passphrase = Unmanaged.passRetained(secret as AnyObject)
    parameters.accessRef = Unmanaged.passRetained(access!)
    var format = SecExternalFormat.formatPKCS12
    var type = SecExternalItemType.itemTypeAggregate
    var items: CFArray?
    status(SecItemImport(data as CFData, nil, &format, &type, [], &parameters,
                         keychain(keychainPath), &items),
           "could not import the identity (wrong passphrase?)")
    for item in (items as? [AnyObject]) ?? [] {
        if CFGetTypeID(item) == SecIdentityGetTypeID() {
            var certificate: SecCertificate?
            if SecIdentityCopyCertificate(item as! SecIdentity, &certificate) == errSecSuccess,
               let certificate {
                print(sha1(SecCertificateCopyData(certificate) as Data))
            }
        } else if CFGetTypeID(item) == SecCertificateGetTypeID() {
            print(sha1(SecCertificateCopyData(item as! SecCertificate) as Data))
        }
    }
}

let arguments = CommandLine.arguments
switch (arguments.count, arguments.count > 1 ? arguments[1] : "") {
case (6, "export"): exportIdentity(arguments[2], arguments[3], arguments[4], arguments[5])
case (4, "import"): importIdentity(arguments[2], arguments[3])
default: fail("usage: kit_identity export <keychain> <sha1> <out.p12> <out.cer> | import <keychain> <in.p12>")
}
