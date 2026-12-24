/* What only the Windows shell does: the Recycle Bin, through its file operation, which is a set of COM interfaces, and
   the folder the person keeps their downloads in. */
#define COBJMACROS
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <objbase.h>
#include <shellapi.h>
#include <shlobj.h>
#include <stdint.h>

/* What each system header may leave out. */
#ifndef FOFX_RECYCLEONDELETE
#define FOFX_RECYCLEONDELETE 0x00080000
#endif
#ifndef FOFX_EARLYFAILURE
#define FOFX_EARLYFAILURE 0x00100000
#endif

enum { RECYCLED = 0, REFUSED = 1, FAILED = 2 };

/* TSF_DELETE_RECYCLE_IF_POSSIBLE: the shell means to recycle the file, not to delete it for good. */
#define RECYCLES 0x80

/* Lets the shell delete only what goes to the Recycle Bin, and notes what it says. It lives on the stack of the call it
   serves, so nothing counts who holds it. */
struct sink {
    IFileOperationProgressSink face;
    BOOL refused;
    HRESULT failed;
};

static HRESULT STDMETHODCALLTYPE query(IFileOperationProgressSink *me, REFIID id, void **out) {
    if (IsEqualIID(id, &IID_IUnknown) || IsEqualIID(id, &IID_IFileOperationProgressSink)) {
        *out = me;
        return S_OK;
    }
    *out = NULL;
    return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE hold(IFileOperationProgressSink *me) { (void)me; return 2; }
static ULONG STDMETHODCALLTYPE let_go(IFileOperationProgressSink *me) { (void)me; return 1; }

static HRESULT STDMETHODCALLTYPE start(IFileOperationProgressSink *me) { (void)me; return S_OK; }
static HRESULT STDMETHODCALLTYPE finish(IFileOperationProgressSink *me, HRESULT done) { (void)me; (void)done; return S_OK; }
static HRESULT STDMETHODCALLTYPE pre_rename(IFileOperationProgressSink *me, DWORD flags, IShellItem *item, LPCWSTR name) {
    (void)me; (void)flags; (void)item; (void)name;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE post_rename(IFileOperationProgressSink *me, DWORD flags, IShellItem *item, LPCWSTR name,
                                             HRESULT done, IShellItem *made) {
    (void)me; (void)flags; (void)item; (void)name; (void)done; (void)made;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE pre_place(IFileOperationProgressSink *me, DWORD flags, IShellItem *item, IShellItem *into,
                                           LPCWSTR name) {
    (void)me; (void)flags; (void)item; (void)into; (void)name;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE post_place(IFileOperationProgressSink *me, DWORD flags, IShellItem *item, IShellItem *into,
                                            LPCWSTR name, HRESULT done, IShellItem *made) {
    (void)me; (void)flags; (void)item; (void)into; (void)name; (void)done; (void)made;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE pre_delete(IFileOperationProgressSink *me, DWORD flags, IShellItem *item) {
    (void)item;
    if (flags & RECYCLES) return S_OK;
    ((struct sink *)me)->refused = TRUE;
    return E_ABORT;
}
static HRESULT STDMETHODCALLTYPE post_delete(IFileOperationProgressSink *me, DWORD flags, IShellItem *item, HRESULT done,
                                             IShellItem *made) {
    (void)flags; (void)item; (void)made;
    if (FAILED(done)) ((struct sink *)me)->failed = done;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE pre_new(IFileOperationProgressSink *me, DWORD flags, IShellItem *into, LPCWSTR name) {
    (void)me; (void)flags; (void)into; (void)name;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE post_new(IFileOperationProgressSink *me, DWORD flags, IShellItem *into, LPCWSTR name,
                                          LPCWSTR template_name, DWORD attributes, HRESULT done, IShellItem *made) {
    (void)me; (void)flags; (void)into; (void)name; (void)template_name; (void)attributes; (void)done; (void)made;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE progress(IFileOperationProgressSink *me, UINT total, UINT so_far) {
    (void)me; (void)total; (void)so_far;
    return S_OK;
}

static IFileOperationProgressSinkVtbl calls = {
    .QueryInterface = query,
    .AddRef = hold,
    .Release = let_go,
    .StartOperations = start,
    .FinishOperations = finish,
    .PreRenameItem = pre_rename,
    .PostRenameItem = post_rename,
    .PreMoveItem = pre_place,
    .PostMoveItem = post_place,
    .PreCopyItem = pre_place,
    .PostCopyItem = post_place,
    .PreDeleteItem = pre_delete,
    .PostDeleteItem = post_delete,
    .PreNewItem = pre_new,
    .PostNewItem = post_new,
    .UpdateProgress = progress,
    .ResetTimer = start,
    .PauseTimer = start,
    .ResumeTimer = start,
};

struct job {
    const wchar_t *path;
    int32_t did;
    HRESULT code;
};

static HRESULT recycle(const wchar_t *path, struct sink *sink, HRESULT *performed) {
    IFileOperation *operation = NULL;
    IShellItem *item = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_FileOperation, NULL, CLSCTX_ALL, &IID_IFileOperation, (void **)&operation);
    if (FAILED(hr)) return hr;
    hr = IFileOperation_SetOperationFlags(operation, FOF_NO_UI | FOF_ALLOWUNDO | FOFX_EARLYFAILURE | FOFX_RECYCLEONDELETE);
    if (SUCCEEDED(hr)) hr = SHCreateItemFromParsingName(path, NULL, &IID_IShellItem, (void **)&item);
    if (SUCCEEDED(hr)) hr = IFileOperation_DeleteItem(operation, item, &sink->face);
    if (SUCCEEDED(hr)) *performed = IFileOperation_PerformOperations(operation);
    if (item) IShellItem_Release(item);
    IFileOperation_Release(operation);
    return hr;
}

static DWORD WINAPI run(void *arg) {
    struct job *job = arg;
    struct sink sink = {.face = {.lpVtbl = &calls}};
    HRESULT performed = S_OK;
    HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    if (SUCCEEDED(hr)) {
        hr = recycle(job->path, &sink, &performed);
        CoUninitialize();
    }
    if (FAILED(hr)) {
        job->did = FAILED;
        job->code = hr;
    } else if (sink.refused) {
        job->did = REFUSED;
    } else {
        job->code = FAILED(sink.failed) ? sink.failed : performed;
        job->did = FAILED(job->code) ? FAILED : RECYCLED;
    }
    return 0;
}

/* Moves the file at `path` to the Recycle Bin. A file the shell would delete for good, as on a disk with no Recycle Bin or
   one too large for it, stays where it is. `code` is why it failed. */
int32_t torrential_recycle(const wchar_t *path, uint32_t *code) {
    /* The shell's file operation needs a single-threaded apartment, so it runs on a thread of its own. */
    struct job job = {.path = path, .did = FAILED, .code = E_FAIL};
    HANDLE thread = CreateThread(NULL, 0, run, &job, 0, NULL);
    if (thread) {
        WaitForSingleObject(thread, INFINITE);
        CloseHandle(thread);
    } else {
        job.code = HRESULT_FROM_WIN32(GetLastError());
    }
    *code = (uint32_t)job.code;
    return job.did;
}

/* What Windows says of the error `code`, in UTF-16. Answers how long it is. */
uint32_t torrential_message(uint32_t code, wchar_t *out, uint32_t room) {
    DWORD len = FormatMessageW(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, NULL, code, 0, out, room, NULL);
    while (len > 0 && (out[len - 1] == L'\r' || out[len - 1] == L'\n' || out[len - 1] == L' ')) len--;
    if (len < room) out[len] = 0;
    return len;
}

/* Writes in `out` where the person's download folder is. Answers 0 when Windows does not say. */
int32_t torrential_downloads(wchar_t *out, uint32_t room) {
    wchar_t *path = NULL;
    int32_t found = 0;
    if (SUCCEEDED(SHGetKnownFolderPath(&FOLDERID_Downloads, 0, NULL, &path)) && (uint32_t)lstrlenW(path) < room) {
        lstrcpyW(out, path);
        found = 1;
    }
    CoTaskMemFree(path);
    return found;
}
