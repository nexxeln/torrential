/* The files of the built web app. `embed.sh` writes built/table.h, which names each and takes in its bytes; without it the
   program carries none. It takes no system header, so it builds for a system whose headers are not here. */
typedef __SIZE_TYPE__ size_t;
typedef __UINT32_TYPE__ uint32_t;
typedef __UINT64_TYPE__ uint64_t;

struct file {
    const char *path;
    const unsigned char *bytes;
    size_t len;
    uint32_t packed;
};

#if __has_include("built/table.h")
#include "built/table.h"
#else
static const struct file files[] = {{0, 0, 0, 0}};
static const uint32_t count = 0;
#endif

uint32_t torrential_file_count(void) { return count; }

uint32_t torrential_file_packed(uint32_t at) { return files[at].packed; }

uint64_t torrential_file_len(uint32_t at, uint32_t of_path) { return of_path ? __builtin_strlen(files[at].path) : files[at].len; }

void torrential_file_copy(uint32_t at, uint32_t of_path, unsigned char *out, size_t len) {
    __builtin_memcpy(out, of_path ? (const unsigned char *)files[at].path : files[at].bytes, len);
}
