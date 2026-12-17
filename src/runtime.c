#include <errno.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/wait.h>

typedef struct {
    int64_t len;
    int64_t cap;
    int64_t *data;
} KazeList;

typedef struct KazeEntry {
    char *key;                 /* owned copy of the key */
    int64_t value;
    struct KazeEntry *chain;   /* next entry in the same bucket */
} KazeEntry;

typedef struct {
    int64_t len;               /* number of entries (insertion order length) */
    int64_t bucket_cap;        /* number of buckets, a power of two */
    KazeEntry **buckets;       /* bucket heads (NULL = empty) */
    KazeEntry **order;         /* entries in insertion order */
    int64_t order_cap;
} KazeMap;

static void kaze_fail(const char *message) {
    fprintf(stderr, "kaze: %s\n", message);
    exit(1);
}

/* ---- M20: self-contained conservative mark & sweep GC ---- */

#define KAZE_GC_HEADER_SIZE 32u
#define KAZE_GC_FLAG_MARKED 1u
#define KAZE_GC_FLAG_ATOMIC 2u
#define KAZE_GC_INITIAL_THRESHOLD (4u * 1024u * 1024u)
#define KAZE_GC_STACK_MARGIN 256u

/* The collector must never be inlined: it has to run in its own frame so the
 * register copy below captures every callee-saved register of its callers.
 * `noipa` also stops GCC from telling callers that a caller-saved register is
 * preserved across an allocation (IPA register allocation would otherwise
 * hide a live pointer from the conservative stack scan). */
#if defined(__GNUC__) && !defined(__clang__)
#define KAZE_GC_NOIPA __attribute__((noinline, noipa))
#else
#define KAZE_GC_NOIPA __attribute__((noinline))
#endif

typedef struct KazeGcHeader {
    struct KazeGcHeader *next;
    uint64_t size;
    uint32_t flags;
    uint32_t reserved;
    uint64_t padding;
} KazeGcHeader;

static KazeGcHeader *kaze_gc_head = NULL;
static uint64_t kaze_gc_bytes_allocated = 0;
static uint64_t kaze_gc_threshold = KAZE_GC_INITIAL_THRESHOLD;
static char *kaze_gc_stack_bottom = NULL;
static void **kaze_gc_roots = NULL;
static size_t kaze_gc_root_count = 0;
static size_t kaze_gc_root_capacity = 0;
static int kaze_gc_state_ready = 0;
static int kaze_gc_argv_root_registered = 0;
static KazeGcHeader **kaze_gc_table = NULL;
static size_t kaze_gc_table_count = 0;
static size_t kaze_gc_table_capacity = 0;
static KazeGcHeader **kaze_gc_mark_stack = NULL;
static size_t kaze_gc_mark_count = 0;
static size_t kaze_gc_mark_capacity = 0;

static char *kaze_gc_payload(KazeGcHeader *header) {
    return (char *)header + KAZE_GC_HEADER_SIZE;
}

static void kaze_gc_table_reserve(size_t needed) {
    if (needed <= kaze_gc_table_capacity) {
        return;
    }
    size_t capacity = kaze_gc_table_capacity == 0 ? 256 : kaze_gc_table_capacity;
    while (capacity < needed) {
        capacity *= 2;
    }
    KazeGcHeader **grown =
        (KazeGcHeader **)realloc(kaze_gc_table, capacity * sizeof(KazeGcHeader *));
    if (grown == NULL) {
        kaze_fail("out of memory");
    }
    kaze_gc_table = grown;
    kaze_gc_table_capacity = capacity;
}

static void kaze_gc_mark_reserve(size_t needed) {
    if (needed <= kaze_gc_mark_capacity) {
        return;
    }
    size_t capacity = kaze_gc_mark_capacity == 0 ? 256 : kaze_gc_mark_capacity;
    while (capacity < needed) {
        capacity *= 2;
    }
    KazeGcHeader **grown =
        (KazeGcHeader **)realloc(kaze_gc_mark_stack, capacity * sizeof(KazeGcHeader *));
    if (grown == NULL) {
        kaze_fail("out of memory");
    }
    kaze_gc_mark_stack = grown;
    kaze_gc_mark_capacity = capacity;
}

static int kaze_gc_compare(const void *left, const void *right) {
    uintptr_t a = (uintptr_t)kaze_gc_payload(*(KazeGcHeader *const *)left);
    uintptr_t b = (uintptr_t)kaze_gc_payload(*(KazeGcHeader *const *)right);
    if (a < b) {
        return -1;
    }
    if (a > b) {
        return 1;
    }
    return 0;
}

static void kaze_gc_build_table(void) {
    size_t count = 0;
    for (KazeGcHeader *header = kaze_gc_head; header != NULL; header = header->next) {
        count++;
    }
    kaze_gc_table_reserve(count);
    size_t index = 0;
    for (KazeGcHeader *header = kaze_gc_head; header != NULL; header = header->next) {
        kaze_gc_table[index++] = header;
    }
    kaze_gc_table_count = index;
    qsort(kaze_gc_table, index, sizeof(KazeGcHeader *), kaze_gc_compare);
}

/* Maps any address inside a managed payload (base or interior) to its header. */
static KazeGcHeader *kaze_gc_find(uintptr_t value) {
    if (value < KAZE_GC_HEADER_SIZE || kaze_gc_table_count == 0) {
        return NULL;
    }
    size_t low = 0;
    size_t high = kaze_gc_table_count;
    while (low < high) {
        size_t middle = low + (high - low) / 2;
        uintptr_t start = (uintptr_t)kaze_gc_payload(kaze_gc_table[middle]);
        if (start <= value) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    if (low == 0) {
        return NULL;
    }
    KazeGcHeader *header = kaze_gc_table[low - 1];
    uintptr_t start = (uintptr_t)kaze_gc_payload(header);
    if (value - start < (uintptr_t)header->size) {
        return header;
    }
    return NULL;
}

static void kaze_gc_mark_header(KazeGcHeader *header) {
    if (header->flags & KAZE_GC_FLAG_MARKED) {
        return;
    }
    header->flags |= KAZE_GC_FLAG_MARKED;
    kaze_gc_mark_reserve(kaze_gc_mark_count + 1);
    kaze_gc_mark_stack[kaze_gc_mark_count++] = header;
}

static void kaze_gc_mark_value(uintptr_t value) {
    if (value < 4096) {
        return;
    }
    KazeGcHeader *header = kaze_gc_find(value);
    if (header != NULL) {
        kaze_gc_mark_header(header);
    }
}

/* Unlink and release one object. Used by `kaze_realloc`; the sweep path walks
 * the list directly instead. */
static void kaze_gc_release(KazeGcHeader *header) {
    KazeGcHeader **link = &kaze_gc_head;
    while (*link != NULL) {
        if (*link == header) {
            *link = header->next;
            if (kaze_gc_bytes_allocated >= header->size) {
                kaze_gc_bytes_allocated -= header->size;
            }
            free(header);
            return;
        }
        link = &(*link)->next;
    }
}

void kaze_gc_add_root(void *address) {
    if (address == NULL) {
        return;
    }
    if (kaze_gc_root_count == kaze_gc_root_capacity) {
        size_t capacity = kaze_gc_root_capacity == 0 ? 32 : kaze_gc_root_capacity * 2;
        void **grown = (void **)realloc(kaze_gc_roots, capacity * sizeof(void *));
        if (grown == NULL) {
            kaze_fail("out of memory");
        }
        kaze_gc_roots = grown;
        kaze_gc_root_capacity = capacity;
    }
    kaze_gc_roots[kaze_gc_root_count++] = address;
}

KAZE_GC_NOIPA void kaze_gc_collect(void) {
    volatile uintptr_t saved_registers[6];
    uintptr_t stack_pointer;
    __asm__ __volatile__(
        "movq %%rbx, %0\n\t"
        "movq %%rbp, %1\n\t"
        "movq %%r12, %2\n\t"
        "movq %%r13, %3\n\t"
        "movq %%r14, %4\n\t"
        "movq %%r15, %5\n\t"
        : "=m"(saved_registers[0]), "=m"(saved_registers[1]),
          "=m"(saved_registers[2]), "=m"(saved_registers[3]),
          "=m"(saved_registers[4]), "=m"(saved_registers[5])
        :
        : "memory");
    __asm__ __volatile__("movq %%rsp, %0" : "=r"(stack_pointer) : : "memory");

    kaze_gc_build_table();
    kaze_gc_mark_count = 0;

    for (size_t i = 0; i < 6; i++) {
        kaze_gc_mark_value(saved_registers[i]);
    }

    size_t root_count = kaze_gc_root_count;
    for (size_t i = 0; i < root_count; i++) {
        kaze_gc_mark_value(*(uintptr_t *)kaze_gc_roots[i]);
    }

    uintptr_t start = stack_pointer & ~(uintptr_t)7u;
    uintptr_t bottom = (uintptr_t)kaze_gc_stack_bottom;
    if (bottom > start) {
        for (uintptr_t word = start; word + sizeof(uintptr_t) <= bottom;
             word += sizeof(uintptr_t)) {
            kaze_gc_mark_value(*(uintptr_t *)word);
        }
    }

    while (kaze_gc_mark_count > 0) {
        KazeGcHeader *header = kaze_gc_mark_stack[--kaze_gc_mark_count];
        if (header->flags & KAZE_GC_FLAG_ATOMIC) {
            continue;
        }
        uintptr_t *words = (uintptr_t *)kaze_gc_payload(header);
        size_t word_count = (size_t)(header->size / sizeof(uintptr_t));
        for (size_t i = 0; i < word_count; i++) {
            kaze_gc_mark_value(words[i]);
        }
    }

    uint64_t live_bytes = 0;
    KazeGcHeader **link = &kaze_gc_head;
    while (*link != NULL) {
        KazeGcHeader *header = *link;
        if (header->flags & KAZE_GC_FLAG_MARKED) {
            header->flags &= ~KAZE_GC_FLAG_MARKED;
            live_bytes += header->size;
            link = &header->next;
        } else {
            *link = header->next;
            free(header);
        }
    }
    kaze_gc_table_count = 0;
    kaze_gc_bytes_allocated = live_bytes;
    uint64_t threshold =
        live_bytes > (UINT64_MAX / 2) ? UINT64_MAX : live_bytes * 2;
    if (threshold < KAZE_GC_INITIAL_THRESHOLD) {
        threshold = KAZE_GC_INITIAL_THRESHOLD;
    }
    kaze_gc_threshold = threshold;
}

static void *kaze_gc_allocate(size_t size, uint32_t flags) {
    if (size == 0) {
        size = 1;
    }
    if (kaze_gc_stack_bottom == NULL) {
        kaze_gc_stack_bottom = (char *)&size + KAZE_GC_STACK_MARGIN;
    }
    if (kaze_gc_bytes_allocated >= kaze_gc_threshold) {
        kaze_gc_collect();
    }
    if (size > SIZE_MAX - KAZE_GC_HEADER_SIZE) {
        kaze_fail("out of memory");
    }
    KazeGcHeader *header = (KazeGcHeader *)malloc(KAZE_GC_HEADER_SIZE + size);
    if (header == NULL) {
        kaze_fail("out of memory");
    }
    header->next = kaze_gc_head;
    header->size = (uint64_t)size;
    header->flags = flags;
    header->reserved = 0;
    header->padding = 0;
    kaze_gc_head = header;
    kaze_gc_bytes_allocated += (uint64_t)size;
    void *payload = kaze_gc_payload(header);
    memset(payload, 0, size);
    return payload;
}

/* All heap values (strings, lists, maps, packs) go through the collector.
 * Plain `kaze_alloc` payloads may contain pointers and are scanned; atomic
 * payloads are byte buffers and are skipped during marking. */
KAZE_GC_NOIPA void *kaze_alloc(size_t size) {
    return kaze_gc_allocate(size, 0);
}

KAZE_GC_NOIPA void *kaze_alloc_atomic(size_t size) {
    return kaze_gc_allocate(size, KAZE_GC_FLAG_ATOMIC);
}

KAZE_GC_NOIPA void *kaze_realloc(void *pointer, size_t size) {
    if (pointer == NULL) {
        return kaze_alloc(size);
    }
    volatile void *pin = pointer;
    KazeGcHeader *header = ((KazeGcHeader *)pointer) - 1;
    uint32_t flags = header->flags & KAZE_GC_FLAG_ATOMIC;
    size_t old_size = (size_t)header->size;
    void *fresh = kaze_gc_allocate(size, flags);
    size_t copy = old_size < size ? old_size : size;
    if (copy > 0) {
        memcpy(fresh, (void *)pin, copy);
    }
    kaze_gc_release(header);
    return fresh;
}

static char *kaze_strdup(const char *text) {
    size_t length = strlen(text);
    char *copy = (char *)kaze_alloc_atomic(length + 1);
    memcpy(copy, text, length + 1);
    return copy;
}

int64_t *kaze_list_new(int64_t capacity) {
    KazeList *list = (KazeList *)kaze_alloc(sizeof(KazeList));
    if (capacity < 4) {
        capacity = 4;
    }
    list->len = 0;
    list->cap = capacity;
    list->data = (int64_t *)kaze_alloc(sizeof(int64_t) * (size_t)capacity);
    return (int64_t *)list;
}

void kaze_list_push(int64_t *handle, int64_t value) {
    KazeList *list = (KazeList *)handle;
    if (list->len >= list->cap) {
        int64_t new_capacity = list->cap * 2;
        int64_t *new_data =
            (int64_t *)kaze_alloc(sizeof(int64_t) * (size_t)new_capacity);
        memcpy(new_data, list->data, sizeof(int64_t) * (size_t)list->len);
        list->data = new_data;
        list->cap = new_capacity;
    }
    list->data[list->len++] = value;
}

int64_t kaze_list_pop(int64_t *handle) {
    KazeList *list = (KazeList *)handle;
    if (list->len <= 0) {
        kaze_fail("pop from empty list");
    }
    return list->data[--list->len];
}

int64_t kaze_list_len(int64_t *handle) {
    return ((KazeList *)handle)->len;
}

int64_t kaze_list_get(int64_t *handle, int64_t index) {
    KazeList *list = (KazeList *)handle;
    if (index < 0 || index >= list->len) {
        kaze_fail("list index out of range");
    }
    return list->data[index];
}

int64_t kaze_list_set(int64_t *handle, int64_t index, int64_t value) {
    KazeList *list = (KazeList *)handle;
    if (index < 0 || index >= list->len) {
        kaze_fail("list index out of range");
    }
    list->data[index] = value;
    return value;
}

static uint64_t kaze_map_hash(const char *key) {
    uint64_t hash = UINT64_C(14695981039346656037);
    const unsigned char *p = (const unsigned char *)key;
    while (*p != 0) {
        hash ^= (uint64_t)*p++;
        hash *= UINT64_C(1099511628211);
    }
    return hash;
}

static KazeEntry *kaze_map_lookup(KazeMap *map, const char *key) {
    uint64_t bucket = kaze_map_hash(key) & (uint64_t)(map->bucket_cap - 1);
    KazeEntry *entry = map->buckets[bucket];
    while (entry != NULL) {
        if (strcmp(entry->key, key) == 0) {
            return entry;
        }
        entry = entry->chain;
    }
    return NULL;
}

static void kaze_map_rehash(KazeMap *map, int64_t new_cap) {
    KazeEntry **new_buckets =
        (KazeEntry **)kaze_alloc(sizeof(KazeEntry *) * (size_t)new_cap);
    for (int64_t i = 0; i < new_cap; i++) {
        new_buckets[i] = NULL;
    }
    for (int64_t i = 0; i < map->len; i++) {
        KazeEntry *entry = map->order[i];
        uint64_t bucket = kaze_map_hash(entry->key) & (uint64_t)(new_cap - 1);
        entry->chain = new_buckets[bucket];
        new_buckets[bucket] = entry;
    }
    map->buckets = new_buckets;
    map->bucket_cap = new_cap;
}

int64_t *kaze_map_new(void) {
    KazeMap *map = (KazeMap *)kaze_alloc(sizeof(KazeMap));
    map->len = 0;
    map->bucket_cap = 16;
    map->buckets =
        (KazeEntry **)kaze_alloc(sizeof(KazeEntry *) * (size_t)map->bucket_cap);
    for (int64_t i = 0; i < map->bucket_cap; i++) {
        map->buckets[i] = NULL;
    }
    map->order_cap = 4;
    map->order =
        (KazeEntry **)kaze_alloc(sizeof(KazeEntry *) * (size_t)map->order_cap);
    return (int64_t *)map;
}

void kaze_map_set(int64_t *handle, const char *key, int64_t value) {
    KazeMap *map = (KazeMap *)handle;
    KazeEntry *existing = kaze_map_lookup(map, key);
    if (existing != NULL) {
        existing->value = value;
        return;
    }
    if (map->len >= map->order_cap) {
        int64_t new_capacity = map->order_cap * 2;
        KazeEntry **new_order =
            (KazeEntry **)kaze_alloc(sizeof(KazeEntry *) * (size_t)new_capacity);
        memcpy(new_order, map->order, sizeof(KazeEntry *) * (size_t)map->len);
        map->order = new_order;
        map->order_cap = new_capacity;
    }
    KazeEntry *entry = (KazeEntry *)kaze_alloc(sizeof(KazeEntry));
    entry->key = kaze_strdup(key);
    entry->value = value;
    uint64_t bucket =
        kaze_map_hash(entry->key) & (uint64_t)(map->bucket_cap - 1);
    entry->chain = map->buckets[bucket];
    map->buckets[bucket] = entry;
    map->order[map->len] = entry;
    map->len++;
    if (map->len * 4 > map->bucket_cap * 3) {
        kaze_map_rehash(map, map->bucket_cap * 2);
    }
}

int64_t kaze_map_get(int64_t *handle, const char *key) {
    KazeMap *map = (KazeMap *)handle;
    KazeEntry *entry = kaze_map_lookup(map, key);
    if (entry == NULL) {
        kaze_fail("key not found");
    }
    return entry->value;
}

int64_t kaze_map_has(int64_t *handle, const char *key) {
    return kaze_map_lookup((KazeMap *)handle, key) != NULL ? 1 : 0;
}

int64_t kaze_map_len(int64_t *handle) {
    return ((KazeMap *)handle)->len;
}

int64_t *kaze_map_keys(int64_t *handle) {
    KazeMap *map = (KazeMap *)handle;
    int64_t *list = kaze_list_new(map->len);
    for (int64_t i = 0; i < map->len; i++) {
        /* Each key is copied so the result stays valid after free_map. */
        kaze_list_push(list, (int64_t)(uintptr_t)kaze_strdup(map->order[i]->key));
    }
    return list;
}

int64_t *kaze_split(const char *text, const char *separator) {
    int64_t *list = kaze_list_new(4);
    if (separator[0] == '\0') {
        kaze_list_push(list, (int64_t)(uintptr_t)kaze_strdup(text));
        return list;
    }
    size_t separator_length = strlen(separator);
    const char *start = text;
    const char *match = strstr(start, separator);
    while (match != NULL) {
        size_t length = (size_t)(match - start);
        char *piece = (char *)kaze_alloc_atomic(length + 1);
        memcpy(piece, start, length);
        piece[length] = '\0';
        kaze_list_push(list, (int64_t)(uintptr_t)piece);
        start = match + separator_length;
        match = strstr(start, separator);
    }
    kaze_list_push(list, (int64_t)(uintptr_t)kaze_strdup(start));
    return list;
}

static int64_t *kaze_range_impl(int64_t start, int64_t end) {
    int64_t *list = kaze_list_new(4);
    for (int64_t value = start; value < end; value++) {
        kaze_list_push(list, value);
    }
    return list;
}

int64_t *kaze_range1(int64_t end) {
    return kaze_range_impl(0, end);
}

int64_t *kaze_range2(int64_t start, int64_t end) {
    return kaze_range_impl(start, end);
}

/* ---- M7: command line, environment, file I/O and external commands ---- */

static int kaze_argc_stored = 0;
static char **kaze_argv_stored = NULL;

void kaze_init_args(int argc, char **argv) {
    /* Initialize the collector explicitly on the first call.  The static
     * initializers above already produce this state; assigning it here keeps
     * the "start with an empty heap and an empty root set" invariant in the
     * same place as the stack-bottom recording, as the M20 design requires.
     * A second call must not drop roots that were registered after the first
     * call (the generated main wrapper registers globals right after us), so
     * the reset only runs while the state is still untouched. */
    if (!kaze_gc_state_ready) {
        kaze_gc_head = NULL;
        kaze_gc_bytes_allocated = 0;
        kaze_gc_threshold = KAZE_GC_INITIAL_THRESHOLD;
        kaze_gc_table_count = 0;
        kaze_gc_mark_count = 0;
        kaze_gc_root_count = 0;
        kaze_gc_state_ready = 1;
    }
    kaze_argc_stored = argc;
    kaze_argv_stored = argv;
    /* Record the top of the live stack.  The small margin keeps the main
     * wrapper's frame (and any inlined `kaze_init_args` locals) inside the
     * range scanned by `kaze_gc_collect`. */
    kaze_gc_stack_bottom = (char *)&argc + KAZE_GC_STACK_MARGIN;
    /* Register the argv backing store exactly once; repeated calls must not
     * grow the root set. */
    if (!kaze_gc_argv_root_registered) {
        kaze_gc_add_root(&kaze_argv_stored);
        kaze_gc_argv_root_registered = 1;
    }
}

int64_t *kaze_args(void) {
    int64_t *list = kaze_list_new(kaze_argc_stored);
    for (int i = 0; i < kaze_argc_stored; i++) {
        kaze_list_push(list, (int64_t)(uintptr_t)kaze_argv_stored[i]);
    }
    return list;
}

const char *kaze_env(const char *name) {
    const char *value = getenv(name);
    return value != NULL ? value : "";
}

void kaze_exit(int64_t code) {
    exit((int)code);
}

static char *kaze_read_stream(FILE *stream) {
    size_t capacity = 4096;
    size_t length = 0;
    char *buffer = (char *)kaze_alloc_atomic(capacity);
    size_t read_count;
    while ((read_count = fread(buffer + length, 1, capacity - length - 1, stream)) > 0) {
        length += read_count;
        if (length + 1 >= capacity) {
            capacity *= 2;
            buffer = (char *)kaze_realloc(buffer, capacity);
        }
    }
    if (ferror(stream)) {
        kaze_fail("read error");
    }
    buffer[length] = '\0';
    return buffer;
}

static void kaze_file_error(const char *action, const char *path) {
    fprintf(stderr, "kaze: cannot %s file '%s'\n", action, path);
    exit(1);
}

const char *kaze_read_file(const char *path) {
    FILE *file = fopen(path, "rb");
    if (file == NULL) {
        kaze_file_error("read", path);
    }
    char *content = kaze_read_stream(file);
    fclose(file);
    return content;
}

void kaze_write_file(const char *path, const char *content) {
    FILE *file = fopen(path, "wb");
    if (file == NULL) {
        kaze_file_error("write", path);
    }
    size_t length = strlen(content);
    if (length > 0 && fwrite(content, 1, length, file) != length) {
        fclose(file);
        kaze_file_error("write", path);
    }
    if (fclose(file) != 0) {
        kaze_file_error("write", path);
    }
}

int64_t kaze_file_exists(const char *path) {
    return access(path, F_OK) == 0 ? 1 : 0;
}

int64_t *kaze_read_lines(const char *path) {
    const char *text = kaze_read_file(path);
    int64_t *list = kaze_list_new(4);
    const char *start = text;
    const char *cursor = text;
    for (;;) {
        if (*cursor == '\n') {
            const char *end = cursor;
            if (end > start && end[-1] == '\r') {
                end--;
            }
            size_t length = (size_t)(end - start);
            char *line = (char *)kaze_alloc_atomic(length + 1);
            memcpy(line, start, length);
            line[length] = '\0';
            kaze_list_push(list, (int64_t)(uintptr_t)line);
            start = cursor + 1;
        } else if (*cursor == '\0') {
            // Emit the final partial line, but not the empty fragment left by
            // a trailing newline (or the whole empty file).
            if (cursor > start) {
                const char *end = cursor;
                if (end > start && end[-1] == '\r') {
                    end--;
                }
                size_t length = (size_t)(end - start);
                char *line = (char *)kaze_alloc_atomic(length + 1);
                memcpy(line, start, length);
                line[length] = '\0';
                kaze_list_push(list, (int64_t)(uintptr_t)line);
            }
            break;
        }
        cursor++;
    }
    return list;
}

const char *kaze_read_stdin(void) {
    return kaze_read_stream(stdin);
}

void kaze_eprint_int(int64_t value) {
    fprintf(stderr, "%ld\n", (long)value);
}

void kaze_eprint_bool(int64_t value) {
    fputs(value != 0 ? "true\n" : "false\n", stderr);
}

void kaze_eprint_str(const char *value) {
    fprintf(stderr, "%s\n", value);
}

void kaze_eprint_ptr(int64_t value) {
    fprintf(stderr, "0x%lx\n", (unsigned long)value);
}

/* ---- M14: helpers used by the C backend (`src/cgen.rs`) ---- */

void kaze_print_int(int64_t value) {
    printf("%ld\n", (long)value);
}

void kaze_print_bool(int64_t value) {
    fputs(value != 0 ? "true\n" : "false\n", stdout);
}

void kaze_print_str(const char *value) {
    printf("%s\n", value);
}

void kaze_print_ptr(int64_t value) {
    printf("0x%lx\n", (unsigned long)value);
}

int64_t kaze_str_len(const char *text) {
    return (int64_t)strlen(text);
}

int64_t kaze_str_contains(const char *text, const char *needle) {
    return strstr(text, needle) != NULL ? 1 : 0;
}

int64_t kaze_str_eq(const char *left, const char *right) {
    return strcmp(left, right) == 0 ? 1 : 0;
}

char *kaze_str_concat(const char *left, const char *right) {
    size_t left_length = strlen(left);
    size_t right_length = strlen(right);
    char *result = (char *)kaze_alloc_atomic(left_length + right_length + 1);
    memcpy(result, left, left_length);
    memcpy(result + left_length, right, right_length + 1);
    return result;
}

char *kaze_int_to_str(int64_t value) {
    char *buffer = (char *)kaze_alloc_atomic(32);
    snprintf(buffer, 32, "%ld", (long)value);
    return buffer;
}

/* Integer division in C is undefined when the divisor is zero or when
 * `INT64_MIN / -1` overflows; the M13 backend traps with SIGFPE in both
 * cases, so the C backend calls this helper from its guard. */
__attribute__((noreturn)) void kaze_div_trap(void) {
    raise(SIGFPE);
    _Exit(128 + SIGFPE);
}

const char *kaze_exec(const char *command) {
    fflush(NULL);
    FILE *pipe = popen(command, "r");
    if (pipe == NULL) {
        kaze_fail("failed to run command");
    }
    char *output = kaze_read_stream(pipe);
    int status = pclose(pipe);
    if (status == -1 || !WIFEXITED(status) || WEXITSTATUS(status) != 0) {
        fprintf(stderr, "kaze: command failed: %s\n", command);
        exit(1);
    }
    return output;
}

int64_t kaze_exec_code(const char *command) {
    fflush(NULL);
    int status = system(command);
    if (status == -1 || !WIFEXITED(status)) {
        return -1;
    }
    return (int64_t)WEXITSTATUS(status);
}

static int kaze_is_space(char c) {
    return c == ' ' || c == '\t' || c == '\r' || c == '\n';
}

const char *kaze_trim(const char *text) {
    const char *start = text;
    while (*start != '\0' && kaze_is_space(*start)) {
        start++;
    }
    const char *end = start + strlen(start);
    while (end > start && kaze_is_space(end[-1])) {
        end--;
    }
    size_t length = (size_t)(end - start);
    char *result = (char *)kaze_alloc_atomic(length + 1);
    memcpy(result, start, length);
    result[length] = '\0';
    return result;
}

int64_t kaze_starts_with(const char *text, const char *prefix) {
    size_t length = strlen(prefix);
    return strncmp(text, prefix, length) == 0 ? 1 : 0;
}

int64_t kaze_ends_with(const char *text, const char *suffix) {
    size_t text_length = strlen(text);
    size_t suffix_length = strlen(suffix);
    if (suffix_length > text_length) {
        return 0;
    }
    return strcmp(text + text_length - suffix_length, suffix) == 0 ? 1 : 0;
}

const char *kaze_replace(const char *text, const char *from, const char *to) {
    size_t from_length = strlen(from);
    if (from_length == 0) {
        return kaze_strdup(text);
    }
    size_t to_length = strlen(to);
    size_t count = 0;
    const char *cursor = text;
    const char *match;
    while ((match = strstr(cursor, from)) != NULL) {
        count++;
        cursor = match + from_length;
    }

    size_t text_length = strlen(text);
    size_t result_length;
    if (to_length >= from_length) {
        result_length = text_length + count * (to_length - from_length);
    } else {
        result_length = text_length - count * (from_length - to_length);
    }

    char *result = (char *)kaze_alloc_atomic(result_length + 1);
    char *out = result;
    cursor = text;
    while ((match = strstr(cursor, from)) != NULL) {
        size_t prefix_length = (size_t)(match - cursor);
        memcpy(out, cursor, prefix_length);
        out += prefix_length;
        memcpy(out, to, to_length);
        out += to_length;
        cursor = match + from_length;
    }
    strcpy(out, cursor);
    return result;
}

int64_t kaze_to_int(const char *text) {
    char *end = NULL;
    errno = 0;
    long long value = strtoll(text, &end, 10);
    if (end == text || errno == ERANGE) {
        fprintf(stderr, "kaze: invalid integer: '%s'\n", text);
        exit(1);
    }
    while (*end != '\0' && kaze_is_space(*end)) {
        end++;
    }
    if (*end != '\0') {
        fprintf(stderr, "kaze: invalid integer: '%s'\n", text);
        exit(1);
    }
    return (int64_t)value;
}

/* ---- M11: floating point conversions, output and shallow frees ---- */

void kaze_print_float(double value) {
    printf("%g\n", value);
}

void kaze_eprint_float(double value) {
    fprintf(stderr, "%g\n", value);
}

char *kaze_float_to_str(double value) {
    char *buffer = (char *)kaze_alloc_atomic(64);
    snprintf(buffer, 64, "%g", value);
    return buffer;
}

double kaze_str_to_float(const char *text) {
    char *end = NULL;
    errno = 0;
    double value = strtod(text, &end);
    if (end == text || errno == ERANGE) {
        fprintf(stderr, "kaze: invalid float: '%s'\n", text);
        exit(1);
    }
    while (*end != '\0' && kaze_is_space(*end)) {
        end++;
    }
    if (*end != '\0') {
        fprintf(stderr, "kaze: invalid float: '%s'\n", text);
        exit(1);
    }
    return value;
}

double kaze_int_to_float(int64_t value) {
    return (double)value;
}

int64_t kaze_float_to_int(double value) {
    /* Match the x86-64 `cvttsd2si` result: NaN, infinities and values that
     * are out of range become INT64_MIN. */
    if (value != value) {
        return INT64_MIN;
    }
    if (value >= 9223372036854775808.0) {
        return INT64_MIN;
    }
    if (value < -9223372036854775808.0) {
        return INT64_MIN;
    }
    return (int64_t)value;
}

/* Under the collector, explicit frees are no-ops.  The symbols stay for
 * compatibility with programs generated before M20. */
void kaze_list_free(int64_t *handle) {
    (void)handle;
}

void kaze_map_free(int64_t *handle) {
    (void)handle;
}

void kaze_pack_free(void *handle) {
    (void)handle;
}

/* ---- M8: packs, JSON and character operations ---- */

int64_t *kaze_pack_new(int64_t field_count) {
    int64_t count = field_count > 0 ? field_count : 1;
    int64_t *pack = (int64_t *)kaze_alloc(sizeof(int64_t) * (size_t)count);
    for (int64_t i = 0; i < count; i++) {
        pack[i] = 0;
    }
    return pack;
}

typedef enum {
    JSON_OBJECT,
    JSON_ARRAY,
    JSON_STRING,
    JSON_NUMBER,
    JSON_TRUE,
    JSON_FALSE,
    JSON_NULL
} JsonKind;

typedef struct {
    JsonKind kind;
    const char *start;
    const char *end;
    char *decoded;
} JsonValue;

static const char *json_skip_ws(const char *p) {
    while (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') {
        p++;
    }
    return p;
}

static int json_hex_value(char c) {
    if (c >= '0' && c <= '9') {
        return c - '0';
    }
    if (c >= 'a' && c <= 'f') {
        return c - 'a' + 10;
    }
    if (c >= 'A' && c <= 'F') {
        return c - 'A' + 10;
    }
    return -1;
}

static void json_utf8_encode(char **out, unsigned int code) {
    char *o = *out;
    if (code <= 0x7f) {
        *o++ = (char)code;
    } else if (code <= 0x7ff) {
        *o++ = (char)(0xc0 | (code >> 6));
        *o++ = (char)(0x80 | (code & 0x3f));
    } else if (code <= 0xffff) {
        *o++ = (char)(0xe0 | (code >> 12));
        *o++ = (char)(0x80 | ((code >> 6) & 0x3f));
        *o++ = (char)(0x80 | (code & 0x3f));
    } else {
        *o++ = (char)(0xf0 | (code >> 18));
        *o++ = (char)(0x80 | ((code >> 12) & 0x3f));
        *o++ = (char)(0x80 | ((code >> 6) & 0x3f));
        *o++ = (char)(0x80 | (code & 0x3f));
    }
    *out = o;
}

static char *json_copy_range(const char *start, const char *end) {
    size_t length = (size_t)(end - start);
    char *copy = (char *)kaze_alloc_atomic(length + 1);
    memcpy(copy, start, length);
    copy[length] = '\0';
    return copy;
}

static const char *json_parse_value(const char *p, JsonValue *out);

static const char *json_parse_string(const char *p, JsonValue *out) {
    if (*p != '"') {
        return NULL;
    }
    p++;
    size_t length = strlen(p);
    char *buffer = (char *)kaze_alloc_atomic(length + 1);
    char *o = buffer;
    while (*p != '\0') {
        unsigned char c = (unsigned char)*p;
        if (c == '"') {
            p++;
            *o = '\0';
            out->kind = JSON_STRING;
            out->start = p;
            out->end = p;
            out->decoded = buffer;
            return p;
        }
        if (c < 0x20) {
            return NULL;
        }
        if (c == '\\') {
            p++;
            switch (*p) {
                case '"': *o++ = '"'; p++; break;
                case '\\': *o++ = '\\'; p++; break;
                case '/': *o++ = '/'; p++; break;
                case 'b': *o++ = '\b'; p++; break;
                case 'f': *o++ = '\f'; p++; break;
                case 'n': *o++ = '\n'; p++; break;
                case 'r': *o++ = '\r'; p++; break;
                case 't': *o++ = '\t'; p++; break;
                case 'u': {
                    if (json_hex_value(p[1]) < 0 || json_hex_value(p[2]) < 0 ||
                        json_hex_value(p[3]) < 0 || json_hex_value(p[4]) < 0) {
                        return NULL;
                    }
                    unsigned int code =
                        (unsigned int)((json_hex_value(p[1]) << 12) |
                                       (json_hex_value(p[2]) << 8) |
                                       (json_hex_value(p[3]) << 4) |
                                       json_hex_value(p[4]));
                    p += 5;
                    if (code >= 0xd800 && code <= 0xdbff) {
                        // Combine a UTF-16 high surrogate with the following
                        // low surrogate (`\uXXXX\uXXXX`).
                        if (p[0] != '\\' || p[1] != 'u' ||
                            json_hex_value(p[2]) < 0 ||
                            json_hex_value(p[3]) < 0 ||
                            json_hex_value(p[4]) < 0 ||
                            json_hex_value(p[5]) < 0) {
                            return NULL;
                        }
                        unsigned int low =
                            (unsigned int)((json_hex_value(p[2]) << 12) |
                                           (json_hex_value(p[3]) << 8) |
                                           (json_hex_value(p[4]) << 4) |
                                           json_hex_value(p[5]));
                        if (low < 0xdc00 || low > 0xdfff) {
                            return NULL;
                        }
                        code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                        p += 6;
                    } else if (code >= 0xdc00 && code <= 0xdfff) {
                        return NULL;
                    }
                    json_utf8_encode(&o, code);
                    break;
                }
                default:
                    return NULL;
            }
        } else {
            *o++ = (char)c;
            p++;
        }
    }
    return NULL;
}

static const char *json_parse_number(const char *p, JsonValue *out) {
    const char *start = p;
    if (*p == '-') {
        p++;
    }
    if (*p == '0') {
        p++;
    } else if (*p >= '1' && *p <= '9') {
        while (*p >= '0' && *p <= '9') {
            p++;
        }
    } else {
        return NULL;
    }
    if (*p == '.') {
        p++;
        if (!(*p >= '0' && *p <= '9')) {
            return NULL;
        }
        while (*p >= '0' && *p <= '9') {
            p++;
        }
    }
    if (*p == 'e' || *p == 'E') {
        p++;
        if (*p == '+' || *p == '-') {
            p++;
        }
        if (!(*p >= '0' && *p <= '9')) {
            return NULL;
        }
        while (*p >= '0' && *p <= '9') {
            p++;
        }
    }
    out->kind = JSON_NUMBER;
    out->start = start;
    out->end = p;
    out->decoded = NULL;
    return p;
}

static const char *json_parse_object(const char *p, JsonValue *out) {
    const char *start = p;
    p++;
    p = json_skip_ws(p);
    if (*p == '}') {
        p++;
        out->kind = JSON_OBJECT;
        out->start = start;
        out->end = p;
        out->decoded = NULL;
        return p;
    }
    for (;;) {
        JsonValue key;
        p = json_parse_string(p, &key);
        if (p == NULL) {
            return NULL;
        }
        p = json_skip_ws(p);
        if (*p != ':') {
            return NULL;
        }
        p++;
        JsonValue value;
        p = json_parse_value(p, &value);
        if (p == NULL) {
            return NULL;
        }
        p = json_skip_ws(p);
        if (*p == ',') {
            p++;
            p = json_skip_ws(p);
            continue;
        }
        if (*p == '}') {
            p++;
            break;
        }
        return NULL;
    }
    out->kind = JSON_OBJECT;
    out->start = start;
    out->end = p;
    out->decoded = NULL;
    return p;
}

static const char *json_parse_array(const char *p, JsonValue *out) {
    const char *start = p;
    p++;
    p = json_skip_ws(p);
    if (*p == ']') {
        p++;
        out->kind = JSON_ARRAY;
        out->start = start;
        out->end = p;
        out->decoded = NULL;
        return p;
    }
    for (;;) {
        JsonValue value;
        p = json_parse_value(p, &value);
        if (p == NULL) {
            return NULL;
        }
        p = json_skip_ws(p);
        if (*p == ',') {
            p++;
            continue;
        }
        if (*p == ']') {
            p++;
            break;
        }
        return NULL;
    }
    out->kind = JSON_ARRAY;
    out->start = start;
    out->end = p;
    out->decoded = NULL;
    return p;
}

static const char *json_parse_value(const char *p, JsonValue *out) {
    p = json_skip_ws(p);
    switch (*p) {
        case '{':
            return json_parse_object(p, out);
        case '[':
            return json_parse_array(p, out);
        case '"': {
            const char *start = p;
            const char *next = json_parse_string(p, out);
            if (next != NULL) {
                out->start = start;
                out->end = next;
            }
            return next;
        }
        case 't':
            if (strncmp(p, "true", 4) == 0) {
                out->kind = JSON_TRUE;
                out->start = p;
                out->end = p + 4;
                out->decoded = NULL;
                return p + 4;
            }
            return NULL;
        case 'f':
            if (strncmp(p, "false", 5) == 0) {
                out->kind = JSON_FALSE;
                out->start = p;
                out->end = p + 5;
                out->decoded = NULL;
                return p + 5;
            }
            return NULL;
        case 'n':
            if (strncmp(p, "null", 4) == 0) {
                out->kind = JSON_NULL;
                out->start = p;
                out->end = p + 4;
                out->decoded = NULL;
                return p + 4;
            }
            return NULL;
        default:
            if (*p == '-' || (*p >= '0' && *p <= '9')) {
                return json_parse_number(p, out);
            }
            return NULL;
    }
}

static JsonValue json_parse_document(const char *json) {
    JsonValue root;
    const char *p = json_parse_value(json, &root);
    if (p == NULL) {
        kaze_fail("invalid JSON");
    }
    p = json_skip_ws(p);
    if (*p != '\0') {
        kaze_fail("invalid JSON");
    }
    return root;
}

const char *kaze_json_get(const char *json, const char *key) {
    JsonValue root = json_parse_document(json);
    if (root.kind != JSON_OBJECT) {
        kaze_fail("json_get expects a JSON object");
    }
    const char *p = json_skip_ws(root.start + 1);
    if (*p == '}') {
        kaze_fail("key not found");
    }
    for (;;) {
        JsonValue key_value;
        p = json_parse_string(p, &key_value);
        if (p == NULL) {
            kaze_fail("invalid JSON");
        }
        p = json_skip_ws(p);
        if (*p != ':') {
            kaze_fail("invalid JSON");
        }
        p++;
        JsonValue value;
        p = json_parse_value(p, &value);
        if (p == NULL) {
            kaze_fail("invalid JSON");
        }
        if (strcmp(key_value.decoded, key) == 0) {
            if (value.kind == JSON_STRING) {
                return value.decoded;
            }
            return json_copy_range(value.start, value.end);
        }
        p = json_skip_ws(p);
        if (*p == ',') {
            p++;
            p = json_skip_ws(p);
            continue;
        }
        if (*p == '}') {
            break;
        }
        kaze_fail("invalid JSON");
    }
    kaze_fail("key not found");
    return NULL;
}

int64_t kaze_json_has(const char *json, const char *key) {
    JsonValue root = json_parse_document(json);
    if (root.kind != JSON_OBJECT) {
        kaze_fail("json_has expects a JSON object");
    }
    const char *p = json_skip_ws(root.start + 1);
    if (*p == '}') {
        return 0;
    }
    for (;;) {
        JsonValue key_value;
        p = json_parse_string(p, &key_value);
        if (p == NULL) {
            kaze_fail("invalid JSON");
        }
        p = json_skip_ws(p);
        if (*p != ':') {
            kaze_fail("invalid JSON");
        }
        p++;
        JsonValue value;
        p = json_parse_value(p, &value);
        if (p == NULL) {
            kaze_fail("invalid JSON");
        }
        int found = strcmp(key_value.decoded, key) == 0;
        if (found) {
            return 1;
        }
        p = json_skip_ws(p);
        if (*p == ',') {
            p++;
            p = json_skip_ws(p);
            continue;
        }
        if (*p == '}') {
            break;
        }
        kaze_fail("invalid JSON");
    }
    return 0;
}

int64_t *kaze_json_array(const char *json) {
    JsonValue root = json_parse_document(json);
    if (root.kind != JSON_ARRAY) {
        kaze_fail("json_array expects a JSON array");
    }
    int64_t *list = kaze_list_new(4);
    const char *p = json_skip_ws(root.start + 1);
    if (*p == ']') {
        return list;
    }
    for (;;) {
        JsonValue value;
        p = json_parse_value(p, &value);
        if (p == NULL) {
            kaze_fail("invalid JSON");
        }
        if (value.kind == JSON_STRING) {
            kaze_list_push(list, (int64_t)(uintptr_t)value.decoded);
        } else {
            char *text = json_copy_range(value.start, value.end);
            kaze_list_push(list, (int64_t)(uintptr_t)text);
        }
        p = json_skip_ws(p);
        if (*p == ',') {
            p++;
            continue;
        }
        if (*p == ']') {
            break;
        }
        kaze_fail("invalid JSON");
    }
    return list;
}

static void json_buffer_append(char **buffer, size_t *length, size_t *capacity,
                               const char *text, size_t count) {
    if (*length + count + 1 > *capacity) {
        while (*length + count + 1 > *capacity) {
            *capacity *= 2;
        }
        char *grown = (char *)kaze_realloc(*buffer, *capacity);
        *buffer = grown;
    }
    memcpy(*buffer + *length, text, count);
    *length += count;
}

static void json_buffer_append_escaped(char **buffer, size_t *length,
                                       size_t *capacity, const char *text) {
    json_buffer_append(buffer, length, capacity, "\"", 1);
    for (const unsigned char *p = (const unsigned char *)text; *p != '\0'; p++) {
        char escaped[8];
        switch (*p) {
            case '"':
                json_buffer_append(buffer, length, capacity, "\\\"", 2);
                break;
            case '\\':
                json_buffer_append(buffer, length, capacity, "\\\\", 2);
                break;
            case '\n':
                json_buffer_append(buffer, length, capacity, "\\n", 2);
                break;
            case '\r':
                json_buffer_append(buffer, length, capacity, "\\r", 2);
                break;
            case '\t':
                json_buffer_append(buffer, length, capacity, "\\t", 2);
                break;
            default:
                if (*p < 0x20) {
                    snprintf(escaped, sizeof(escaped), "\\u%04x", (unsigned int)*p);
                    json_buffer_append(buffer, length, capacity, escaped, 6);
                } else {
                    json_buffer_append(buffer, length, capacity, (const char *)p, 1);
                }
                break;
        }
    }
    json_buffer_append(buffer, length, capacity, "\"", 1);
}

const char *kaze_json_encode_map(int64_t *handle) {
    KazeMap *map = (KazeMap *)handle;
    size_t capacity = 64;
    size_t length = 0;
    char *buffer = (char *)kaze_alloc_atomic(capacity);
    json_buffer_append(&buffer, &length, &capacity, "{", 1);
    for (int64_t i = 0; i < map->len; i++) {
        if (i > 0) {
            json_buffer_append(&buffer, &length, &capacity, ",", 1);
        }
        json_buffer_append_escaped(&buffer, &length, &capacity, map->order[i]->key);
        json_buffer_append(&buffer, &length, &capacity, ":", 1);
        json_buffer_append_escaped(&buffer, &length, &capacity,
                                   (const char *)(uintptr_t)map->order[i]->value);
    }
    json_buffer_append(&buffer, &length, &capacity, "}", 1);
    buffer[length] = '\0';
    return buffer;
}

const char *kaze_char_at(const char *text, int64_t index) {
    int64_t length = (int64_t)strlen(text);
    if (index < 0 || index >= length) {
        kaze_fail("char_at index out of range");
    }
    char *result = (char *)kaze_alloc_atomic(2);
    result[0] = text[index];
    result[1] = '\0';
    return result;
}

const char *kaze_substr(const char *text, int64_t start, int64_t length) {
    int64_t text_length = (int64_t)strlen(text);
    if (start < 0 || length < 0 || start > text_length ||
        length > text_length - start) {
        kaze_fail("substr range out of bounds");
    }
    char *result = (char *)kaze_alloc_atomic((size_t)length + 1);
    memcpy(result, text + start, (size_t)length);
    result[length] = '\0';
    return result;
}
