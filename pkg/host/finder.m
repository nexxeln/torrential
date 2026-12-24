/* The Finder Trash, through NSFileManager, which only Objective-C reaches. */
#import <Foundation/Foundation.h>
#include <string.h>

enum { TRASHED = 0, NO_TRASH = 1, FAILED = 2 };

static void tell(char *out, size_t room, const char *text) {
    if (room > 0) strlcpy(out, text ? text : "", room);
}

/* Moves the file at `path` to the Trash, as Finder does. `trashItemAtURL` never deletes: on a disk with no Trash it
   fails. Writes in `out` where the file is now, or nothing when the Trash does not say, and when it fails why. */
int32_t torrential_finder_trash(const char *path, char *out, size_t room) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        NSURL *moved = nil;
        NSError *error = nil;
        tell(out, room, "");
        if ([[NSFileManager defaultManager] trashItemAtURL:url resultingItemURL:&moved error:&error]) {
            tell(out, room, moved.path.UTF8String);
            return TRASHED;
        }
        if (error.code == NSFeatureUnsupportedError) return NO_TRASH;
        tell(out, room, error.localizedDescription.UTF8String);
        return FAILED;
    }
}
