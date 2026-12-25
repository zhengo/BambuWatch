#include <stdint.h>
#include <stddef.h>
void *bw_new(const uint8_t *sid, const uint8_t *code);
size_t bw_step(void *p,const uint8_t *input,size_t n,uint8_t *output,size_t capacity);
void bw_drop(void *p);
// Offline fixture. No real server, device store or socket.
int32_t pd3_check(const uint8_t *text, size_t n);
int32_t pd3_demo(uint8_t *display);
// PD3 mock only. Endpoint receives 7 bytes (IPv4, big-endian port, remaining seconds).
void *pd3_new(const uint8_t *text,size_t n,uint16_t saved,uint8_t *endpoint);
void pd3_drop(void *p);
size_t pd3_step(void *p,const uint8_t *input,size_t n,uint8_t *output,size_t capacity);
void *pd3_live_new(const uint8_t *text,size_t n,uint8_t *endpoint);
size_t pd3_live_take(void *p,uint8_t *out,size_t cap);
size_t pd3_live_finish(void *p,int32_t added,uint8_t *out,size_t cap);
// Reverse direction only. The returned wire bytes are TLS records.
void *pd3_send_new(const uint8_t *text,size_t n,uint16_t count,uint8_t *endpoint);
size_t pd3_send_selected(void *p,const uint8_t *data,size_t n,uint8_t *out,size_t capacity);
