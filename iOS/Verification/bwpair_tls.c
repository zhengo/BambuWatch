// Offline TLS interoperability fixture only. No socket, filesystem key, or application data.
#include <openssl/ssl.h>
#include <openssl/x509v3.h>
#include <openssl/rand.h>
#include <openssl/err.h>
#include <assert.h>
#include <string.h>
#include <stdio.h>

enum scenario { VALID, WRONG_HOST, WRONG_ANCHOR, EXPIRED, CLIENT_ONLY, OLD_TLS };
static const char server_name[] = "bwpair.local";
static void extension(X509 *cert, int nid, const char *text) {
    X509_EXTENSION *ext = X509V3_EXT_conf_nid(NULL, NULL, nid, text);
    assert(ext && X509_add_ext(cert, ext, -1));
    X509_EXTENSION_free(ext);
}
static X509 *leaf(EVP_PKEY *key, enum scenario test) {
    X509 *x = X509_new();
    assert(x && X509_set_version(x, 2));
    unsigned char serial[16];
    assert(RAND_bytes(serial, sizeof serial));
    BIGNUM *number = BN_bin2bn(serial, sizeof serial, NULL);
    assert(number && BN_to_ASN1_INTEGER(number, X509_get_serialNumber(x)));
    BN_free(number);
    assert(X509_gmtime_adj(X509_getm_notBefore(x), -30));
    assert(X509_gmtime_adj(X509_getm_notAfter(x), test == EXPIRED ? -1 : 120));
    X509_NAME *name = X509_get_subject_name(x);
    assert(X509_NAME_add_entry_by_txt(name, "CN", MBSTRING_ASC,
                                      (const unsigned char *)server_name, -1, -1, 0));
    assert(X509_set_issuer_name(x, name) && X509_set_pubkey(x, key));
    extension(x, NID_basic_constraints, "critical,CA:FALSE");
    extension(x, NID_key_usage, "critical,digitalSignature");
    extension(x, NID_ext_key_usage, test == CLIENT_ONLY ? "clientAuth" : "serverAuth");
    extension(x, NID_subject_alt_name, "DNS:bwpair.local");
    assert(X509_sign(x, key, EVP_sha256()) > 0 && X509_verify(x,key) == 1);
    assert(X509_check_ca(x) == 0);
    return x;
}
static SSL_CTX *context(void) {
    SSL_CTX *ctx = SSL_CTX_new(TLS_method());
    assert(ctx && SSL_CTX_set_min_proto_version(ctx, TLS1_3_VERSION));
    assert(SSL_CTX_set_max_proto_version(ctx, TLS1_3_VERSION));
    SSL_CTX_set_session_cache_mode(ctx, SSL_SESS_CACHE_OFF);
    SSL_CTX_set_options(ctx, SSL_OP_NO_TICKET);
    assert(SSL_CTX_set_num_tickets(ctx,0) && SSL_CTX_set_max_early_data(ctx,0));
    return ctx;
}
static int progress(SSL *s) {
    if (SSL_is_init_finished(s)) return 1;
    int rc = SSL_do_handshake(s);
    if (rc == 1) return 1;
    int err = SSL_get_error(s,rc);
    return err == SSL_ERROR_WANT_READ || err == SSL_ERROR_WANT_WRITE;
}
static void exports(SSL *s, unsigned char out[36]) {
    const char binding[] = "EXPORTER-Channel-Binding", display[] = "EXPORTER-BWPair-Display-v1";
    unsigned char sid[16], empty = 0;
    for (int i=0;i<16;i++) sid[i] = i;
    assert(SSL_export_keying_material(s,out,32,binding,sizeof binding-1,&empty,0,1));
    assert(SSL_export_keying_material(s,out+32,4,display,sizeof display-1,sid,sizeof sid,1));
    assert(SSL_version(s)==TLS1_3_VERSION && !SSL_session_reused(s));
    assert(SSL_get_early_data_status(s)==SSL_EARLY_DATA_NOT_SENT);
    const unsigned char *alpn; unsigned int size;
    SSL_get0_alpn_selected(s,&alpn,&size);
    assert(!size);
}
static void simulate(enum scenario test, unsigned char out[36]) {
    ERR_clear_error();
    EVP_PKEY *key = EVP_PKEY_Q_keygen(NULL,NULL,"EC","prime256v1");
    assert(key);
    X509 *cert = leaf(key,test);
    SSL_CTX *server = context(), *client = context();
    assert(SSL_CTX_use_certificate(server,cert) && SSL_CTX_use_PrivateKey(server,key));
    SSL_CTX_set_verify(client,SSL_VERIFY_PEER,NULL);
    if (test != WRONG_ANCHOR) assert(X509_STORE_add_cert(SSL_CTX_get_cert_store(client),cert));
    if (test == OLD_TLS) {
        assert(SSL_CTX_set_min_proto_version(client,TLS1_2_VERSION));
        assert(SSL_CTX_set_max_proto_version(client,TLS1_2_VERSION));
    }
    SSL *c = SSL_new(client), *s = SSL_new(server);
    assert(c && s);
    const char *host = test == WRONG_HOST ? "other.local" : server_name;
    assert(SSL_set_tlsext_host_name(c,host) && SSL_set1_host(c,host));
    SSL_set_hostflags(c,X509_CHECK_FLAG_NEVER_CHECK_SUBJECT | X509_CHECK_FLAG_NO_WILDCARDS);
    assert(X509_VERIFY_PARAM_set_flags(SSL_get0_param(c),X509_V_FLAG_CHECK_SS_SIGNATURE));
    BIO *left, *right;
    assert(BIO_new_bio_pair(&left,0,&right,0));
    SSL_set_bio(c,left,left); SSL_set_bio(s,right,right);
    SSL_set_connect_state(c); SSL_set_accept_state(s);
    int ok = 0, failed = 0;
    for (int i=0;i<32;i++) {
        if (!progress(c) || !progress(s)) { failed=1; break; }
        if (SSL_is_init_finished(c) && SSL_is_init_finished(s)) { ok=1; break; }
    }
    assert(test == VALID ? ok : failed);
    if (ok) {
        assert(SSL_get_verify_result(c)==X509_V_OK);
        assert(sk_X509_num(SSL_get_peer_cert_chain(c))==1);
        assert(strcmp(SSL_get_servername(s,TLSEXT_NAMETYPE_host_name),server_name)==0);
        unsigned char other[36];
        exports(c,out); exports(s,other);
        assert(CRYPTO_memcmp(out,other,36)==0);
        OPENSSL_cleanse(other,sizeof other);
    } else if (test != OLD_TLS) {
        long code = SSL_get_verify_result(c);
        assert((test==WRONG_HOST && code==X509_V_ERR_HOSTNAME_MISMATCH) ||
               (test==WRONG_ANCHOR && code==X509_V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT) ||
               (test==EXPIRED && code==X509_V_ERR_CERT_HAS_EXPIRED) ||
               (test==CLIENT_ONLY && code==X509_V_ERR_INVALID_PURPOSE));
    }
    SSL_free(c); SSL_free(s); SSL_CTX_free(client); SSL_CTX_free(server);
    X509_free(cert); EVP_PKEY_free(key);
}
int main(void) {
    unsigned char a[36],b[36];
    simulate(VALID,a); simulate(VALID,b);
    assert(CRYPTO_memcmp(a,b,32)!=0);
    OPENSSL_cleanse(a,sizeof a); OPENSSL_cleanse(b,sizeof b);
    for(int i=WRONG_HOST;i<=OLD_TLS;i++) simulate((enum scenario)i,a);
    puts("PASS in-memory TLS 1.3, ephemeral P-256, both exporters, fresh sessions, five rejections");
}
