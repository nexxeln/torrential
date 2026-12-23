/* The files of the built web app. `embed.sh` writes built/table.h, which names each and takes in its bytes; without it the
   program carries none. */
#include <stddef.h>
#include <stdint.h>
#include <string.h>

struct file {
    const char *path;
    const unsigned char *bytes;
    size_t len;
};

#if __has_include("built/table.h")
#include "built/table.h"
#else
static const struct file files[] = {{0, 0, 0}};
static const uint32_t count = 0;
#endif

uint32_t torrential_file_count(void) { return count; }

uint64_t torrential_file_len(uint32_t at, uint32_t of_path) { return of_path ? strlen(files[at].path) : files[at].len; }

void torrential_file_copy(uint32_t at, uint32_t of_path, unsigned char *out, size_t len) {
    memcpy(out, of_path ? (const unsigned char *)files[at].path : files[at].bytes, len);
}
