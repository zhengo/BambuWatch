// Typecheck only. No listener, no connection, no application target.
import Security
import Foundation
import Network

enum BWExport {
    static func options() -> NWProtocolTLS.Options {
        let options = NWProtocolTLS.Options()
        let p = options.securityProtocolOptions
        sec_protocol_options_set_min_tls_protocol_version(p,.TLSv13)
        sec_protocol_options_set_max_tls_protocol_version(p,.TLSv13)
        sec_protocol_options_set_tls_resumption_enabled(p,false)
        sec_protocol_options_set_tls_tickets_enabled(p,false)
        sec_protocol_options_set_tls_false_start_enabled(p,false)
        return options
    }
    static func bindings(_ metadata:sec_protocol_metadata_t, sid:Data) -> (Data,Data)? {
        guard sid.count == 16, sec_protocol_metadata_get_negotiated_tls_protocol_version(metadata) == .TLSv13 else { return nil }
        func export(_ label:String,_ context:Data,_ length:Int) -> Data? {
            let storage = context.isEmpty ? Data([0]) : context
            return storage.withUnsafeBytes { bytes in
                label.withCString { name in
                    guard let out = sec_protocol_metadata_create_secret_with_context(metadata,label.utf8.count,
                        name,context.count,bytes.bindMemory(to:UInt8.self).baseAddress!,length),
                        (out as DispatchData).count == length else { return nil }
                    return Data(out as DispatchData)
                }
            }
        }
        guard let binding = export("EXPORTER-Channel-Binding",Data(),32),
              let display = export("EXPORTER-BWPair-Display-v1",sid,4) else { return nil }
        return (binding,display)
    }
}
