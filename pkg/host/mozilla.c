/* mozilla.pem, which only the Windows program carries: roots.blood says why. */
typedef __SIZE_TYPE__ size_t;

static const unsigned char list[] = {
#embed "mozilla.pem"
};

size_t torrential_mozilla_len(void) { return sizeof list; }

void torrential_mozilla_copy(unsigned char *out, size_t len) { __builtin_memcpy(out, list, len); }
