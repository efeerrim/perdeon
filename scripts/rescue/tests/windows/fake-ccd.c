/*
 * Simulated Windows CCD for exercising perdeon-rescue.ps1 under PowerShell on Linux.
 *
 * Built twice from this file: as a shared object named "user32.dll", which .NET loads for
 * DllImport("user32.dll"), and with -DFAKE_CCD_CLI as the "fakeccd" command the tests use to
 * play the part of Perdeon, the user and the hardware. All state lives in $FAKE_CCD_STATE.
 *
 * This checks our own logic and marshalling against the documented API contract. It is not
 * evidence about real Windows, drivers or monitors; ci-rescue-test.ps1 is for that.
 */
#define _DEFAULT_SOURCE
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

enum { MAX_HEADS = 4, ADAPTERS = 2 };
enum { ERR_ACCESS = 5, ERR_GEN = 31, ERR_PARAM = 87, ERR_BUFFER = 122, ERR_CONFIG = 1610 };
enum { FAIL_SUPPLIED = 1, FAIL_VIRTUAL = 2, FAIL_CURRENT = 4, FAIL_EXTEND = 8, FAIL_ACCESS = 16, FAIL_STRICT = 32 };
/* PLAIN_DRIVER: what Hyper-V and basic display drivers answer to a virtual-mode-aware query. Mode
 * indexes are packed although the path lacks DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE, which the
 * documentation rules out; seen on Windows Server 2022, 2025 and Windows 11 arm64 CI runners. */
enum { PLAIN_DRIVER = 64, NO_SOURCE_MODE = 128 };
enum { TOPO_INTERNAL = 1, TOPO_CLONE = 2, TOPO_EXTEND = 4, TOPO_EXTERNAL = 8 };

typedef struct { uint32_t type, id; int64_t adapter; uint32_t u[12]; } Mode;           /* 64 bytes */
typedef struct {
    uint32_t src_luid[2], src_id, src_mode, src_status;
    uint32_t tgt_luid[2], tgt_id, tgt_mode, technology, rotation, scaling, refresh[2], scanline;
    int32_t available;
    uint32_t tgt_status, flags;
} Path;                                                                                  /* 72 bytes */
_Static_assert(sizeof(Mode) == 64, "DISPLAYCONFIG_MODE_INFO");
_Static_assert(sizeof(Path) == 72, "DISPLAYCONFIG_PATH_INFO");

typedef struct { int target, x, y; uint32_t w, h, num, den, rotation, scaling; } Head;
typedef struct { int count; Head head[MAX_HEADS]; } Config;
typedef struct { int adapter; uint32_t id; int available; } Target;
typedef struct {
    int64_t luid[ADAPTERS];
    int targets;
    Target target[MAX_HEADS];
    Config active, internal, clone, extend, external;
    uint32_t recent, fail, clipped, applies, saved;
} State;

static State *state(void) {
    static State *mapped;
    if (mapped) return mapped;
    const char *path = getenv("FAKE_CCD_STATE");
    int fd = path ? open(path, O_RDWR | O_CREAT, 0600) : -1;
    if (fd < 0 || ftruncate(fd, sizeof(State)) != 0) { fprintf(stderr, "FAKE_CCD_STATE is unusable\n"); exit(99); }
    mapped = mmap(NULL, sizeof(State), PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    return mapped;
}

static Config *stored(uint32_t topology) {
    State *s = state();
    switch (topology) {
        case TOPO_INTERNAL: return &s->internal;
        case TOPO_CLONE: return &s->clone;
        case TOPO_EXTEND: return &s->extend;
        case TOPO_EXTERNAL: return &s->external;
        default: return NULL;
    }
}

/* Heads of one adapter that share an origin scan out the same source. */
static uint32_t source_id(const Config *c, int index) {
    uint32_t next = 0, ids[MAX_HEADS] = {0};
    State *s = state();
    for (int i = 0; i <= index; i++) {
        int shared = -1;
        for (int j = 0; j < i; j++)
            if (s->target[c->head[j].target].adapter == s->target[c->head[i].target].adapter &&
                c->head[j].x == c->head[i].x && c->head[j].y == c->head[i].y) { shared = j; break; }
        if (shared >= 0) { ids[i] = ids[shared]; continue; }
        next = 0;
        for (int j = 0; j < i; j++)
            if (s->target[c->head[j].target].adapter == s->target[c->head[i].target].adapter && ids[j] >= next) next = ids[j] + 1;
        ids[i] = next;
    }
    return ids[index];
}

static uint32_t add_mode(Mode *modes, uint32_t *count, uint32_t type, uint32_t id, int64_t adapter, const uint32_t u[12]) {
    for (uint32_t i = 0; i < *count; i++)
        if (modes[i].type == type && modes[i].id == id && modes[i].adapter == adapter) return i;
    modes[*count].type = type;
    modes[*count].id = id;
    modes[*count].adapter = adapter;
    memcpy(modes[*count].u, u, sizeof modes[*count].u);
    return (*count)++;
}

static void build(const Config *c, uint32_t flags, Path *paths, uint32_t *np, Mode *modes, uint32_t *nm) {
    State *s = state();
    int virtual_aware = (flags & 0x10) != 0, plain = (s->fail & PLAIN_DRIVER) != 0;
    *np = *nm = 0;
    for (int i = 0; i < c->count; i++) {
        const Head *h = &c->head[i];
        const Target *t = &s->target[h->target];
        int64_t luid = s->luid[t->adapter];
        uint32_t sid = source_id(c, i);
        uint32_t src[12] = {h->w, h->h, 4, (uint32_t)h->x, (uint32_t)h->y};
        uint32_t tgt[12] = {0, 0, 0, 0, h->num, h->den, h->w, h->h, h->w + 160, h->h + 40, 0xFFFF, 1};
        uint32_t desk[12] = {h->w, h->h, 0, 0, h->w, h->h, 0, 0, h->w, h->h};
        Path p = {0};
        memcpy(p.src_luid, &luid, 8);
        memcpy(p.tgt_luid, &luid, 8);
        p.src_id = sid;
        p.src_status = 1;
        p.tgt_id = t->id;
        p.rotation = h->rotation;
        p.scaling = h->scaling;
        p.refresh[0] = h->num;
        p.refresh[1] = h->den;
        p.available = t->available;
        p.flags = 1;
        uint32_t ti = add_mode(modes, nm, 2, t->id, luid, tgt);
        uint32_t si = add_mode(modes, nm, 1, sid, luid, src);
        if (virtual_aware && plain) {
            p.src_mode = si << 16 | 0xFFFF;
            p.tgt_mode = ti << 16 | 0xFFFF;
        } else if (virtual_aware) {
            uint32_t di = add_mode(modes, nm, 3, t->id, luid, desk);
            p.flags |= 8;
            p.src_mode = si << 16 | 0xFFFF;
            p.tgt_mode = ti << 16 | di;
        } else {
            p.src_mode = si;
            p.tgt_mode = ti;
        }
        if (s->fail & NO_SOURCE_MODE) p.src_mode = 0xFFFFFFFF;
        paths[(*np)++] = p;
    }
    if (!(flags & 1)) return;
    for (int t = 0; t < s->targets; t++) {
        int active = 0;
        for (int i = 0; i < c->count; i++) active |= c->head[i].target == t;
        if (active) continue;
        Path p = {0};
        memcpy(p.src_luid, &s->luid[s->target[t].adapter], 8);
        memcpy(p.tgt_luid, &s->luid[s->target[t].adapter], 8);
        p.tgt_id = s->target[t].id;
        p.src_mode = p.tgt_mode = 0xFFFFFFFF;
        p.available = s->target[t].available;
        paths[(*np)++] = p;
    }
}

int GetDisplayConfigBufferSizes(uint32_t flags, uint32_t *np, uint32_t *nm) {
    Path paths[2 * MAX_HEADS];
    Mode modes[3 * MAX_HEADS];
    if (state()->fail & FAIL_ACCESS) return ERR_ACCESS;
    uint32_t base = flags & 7;
    if (base != 1 && base != 2 && base != 4) return ERR_PARAM;
    build(base == 4 ? stored(state()->recent) : &state()->active, flags, paths, np, modes, nm);
    return 0;
}

int QueryDisplayConfig(uint32_t flags, uint32_t *np, Path *paths, uint32_t *nm, Mode *modes, uint32_t *topology) {
    uint32_t want_paths, want_modes;
    if (((flags & 4) != 0) != (topology != NULL)) return ERR_PARAM;
    int rc = GetDisplayConfigBufferSizes(flags, &want_paths, &want_modes);
    if (rc) return rc;
    if (*np < want_paths || *nm < want_modes) return ERR_BUFFER;
    build(flags & 4 ? stored(state()->recent) : &state()->active, flags, paths, np, modes, nm);
    if (topology) *topology = state()->recent;
    return 0;
}

static int find_target(const Path *p) {
    State *s = state();
    for (int t = 0; t < s->targets; t++)
        if (memcmp(p->tgt_luid, &s->luid[s->target[t].adapter], 8) == 0 && s->target[t].id == p->tgt_id) return t;
    return -1;
}

static int supply(uint32_t np, const Path *paths, uint32_t nm, const Mode *modes, uint32_t flags) {
    State *s = state();
    int virtual_aware = (flags & 0x8000) != 0, has_primary = 0;
    int virtual_path = virtual_aware && !(s->fail & PLAIN_DRIVER);
    Config next = {0};
    if (s->fail & FAIL_SUPPLIED || (virtual_aware && s->fail & FAIL_VIRTUAL)) return ERR_CONFIG;
    if (s->fail & FAIL_STRICT && !(flags & 0x400)) return ERR_CONFIG;
    if (!np || !paths || !nm || !modes || np > MAX_HEADS) return ERR_PARAM;
    for (uint32_t i = 0; i < np; i++) {
        const Path *p = &paths[i];
        int t = find_target(p);
        if (!(p->flags & 1) || ((p->flags & 8) != 0) != virtual_path || t < 0) return ERR_PARAM;
        if (!s->target[t].available) return ERR_GEN;
        uint32_t si = virtual_aware ? p->src_mode >> 16 : p->src_mode;
        uint32_t ti = virtual_aware ? p->tgt_mode >> 16 : p->tgt_mode;
        if (si >= nm || ti >= nm || modes[si].type != 1 || modes[ti].type != 2) return ERR_PARAM;
        if (virtual_path && ((p->tgt_mode & 0xFFFF) >= nm || modes[p->tgt_mode & 0xFFFF].type != 3)) return ERR_PARAM;
        if (modes[si].id != p->src_id || memcmp(&modes[si].adapter, p->src_luid, 8)) return ERR_PARAM;
        if (modes[ti].id != p->tgt_id || memcmp(&modes[ti].adapter, p->tgt_luid, 8)) return ERR_PARAM;
        Head *h = &next.head[next.count++];
        *h = (Head){t, (int)modes[si].u[3], (int)modes[si].u[4], modes[si].u[0], modes[si].u[1],
                    modes[ti].u[4], modes[ti].u[5], p->rotation, p->scaling};
        has_primary |= h->x == 0 && h->y == 0;
    }
    if (!has_primary) return ERR_CONFIG;
    if (flags & 0x200) s->saved++;
    if (flags & 0x80) { s->active = next; s->applies++; }
    return 0;
}

int SetDisplayConfig(uint32_t np, const Path *paths, uint32_t nm, const Mode *modes, uint32_t flags) {
    State *s = state();
    uint32_t topology = flags & 0xF;
    int apply = (flags & 0x80) != 0, validate = (flags & 0x40) != 0;
    if (s->fail & FAIL_ACCESS) return ERR_ACCESS;
    if (apply == validate || (topology != 0) == ((flags & 0x20) != 0)) return ERR_PARAM;
    if (flags & 0x20) return supply(np, paths, nm, modes, flags);
    if (np || nm || paths || modes) return ERR_PARAM;
    if ((topology == 0xF && s->fail & FAIL_CURRENT) || (topology == TOPO_EXTEND && s->fail & FAIL_EXTEND)) return ERR_GEN;
    if (topology == 0xF) topology = s->recent;
    Config *c = stored(topology);
    if (!c) return ERR_PARAM;
    Config usable = {0};
    for (int i = 0; i < c->count; i++)
        if (s->target[c->head[i].target].available) usable.head[usable.count++] = c->head[i];
    if (!usable.count || ((topology == TOPO_EXTEND || topology == TOPO_CLONE) && usable.count < 2)) return ERR_GEN;
    if (apply) { s->active = usable; s->recent = topology; s->applies++; }
    return 0;
}

static void put_wide(uint16_t *to, const char *from) { while ((*to++ = (uint8_t)*from++)) {} }

int DisplayConfigGetDeviceInfo(uint32_t *request) {
    State *s = state();
    char text[64];
    int adapter = -1;
    for (int i = 0; i < ADAPTERS; i++) if (memcmp(request + 2, &s->luid[i], 8) == 0) adapter = i;
    if (adapter < 0) return ERR_PARAM;
    if (request[0] == 1 && request[1] == 84) snprintf(text, sizeof text, "\\\\.\\DISPLAY%d", adapter * 2 + (int)request[4] + 1);
    else if (request[0] == 4 && request[1] == 276) snprintf(text, sizeof text, "\\\\?\\PCI#VEN_000%d&DEV_0001#4&%d&0", adapter, adapter);
    else return ERR_PARAM;
    put_wide((uint16_t *)(request + 5), text);
    return 0;
}

int ClipCursor(const void *rect) { state()->clipped = rect != NULL; return 1; }

#ifdef FAKE_CCD_CLI
static void show(void) {
    State *s = state();
    printf("recent=%u applies=%u saved=%u clipped=%u", s->recent, s->applies, s->saved, s->clipped);
    for (int i = 0; i < s->active.count; i++) {
        Head *h = &s->active.head[i];
        printf(" [%d %d,%d %ux%u %u/%u r%u]", h->target, h->x, h->y, h->w, h->h, h->num, h->den, h->rotation);
    }
    printf("\n");
}

static void init(int second_adapter) {
    State *s = state();
    memset(s, 0, sizeof *s);
    s->luid[0] = 0x00000001000A1B2CLL;
    s->luid[1] = 0x000B2C3DLL;
    s->targets = 2;
    s->target[0] = (Target){0, 4353, 1};
    s->target[1] = (Target){second_adapter, 4357, 1};
    /* The second display sits left of and above the primary, rotated, at a fractional rate. */
    s->extend = (Config){2, {{0, 0, 0, 2560, 1440, 144000, 1000, 1, 1}, {1, -1080, -240, 1080, 1920, 60000, 1001, 2, 1}}};
    s->clone = (Config){2, {{0, 0, 0, 1920, 1080, 60000, 1000, 1, 1}, {1, 0, 0, 1920, 1080, 60000, 1000, 1, 1}}};
    s->internal = (Config){1, {{0, 0, 0, 2560, 1440, 144000, 1000, 1, 1}}};
    s->external = (Config){1, {{1, 0, 0, 1920, 1080, 60000, 1001, 1, 1}}};
    s->active = s->extend;
    s->recent = TOPO_EXTEND;
}

int main(int argc, char **argv) {
    State *s = state();
    const char *command = argc > 1 ? argv[1] : "show";
    int a = argc > 2 ? atoi(argv[2]) : 0, b = argc > 3 ? atoi(argv[3]) : 0, c = argc > 4 ? atoi(argv[4]) : 0;
    if (!strcmp(command, "init")) init(a);
    else if (!strcmp(command, "topology")) return SetDisplayConfig(0, NULL, 0, NULL, 0x80 | (uint32_t)a);
    else if (!strcmp(command, "active-from")) s->active = *stored((uint32_t)a);
    else if (!strcmp(command, "size")) { s->active.head[a].w = (uint32_t)b; s->active.head[a].h = (uint32_t)c; }
    else if (!strcmp(command, "move")) { s->active.head[a].x = b; s->active.head[a].y = c; }
    else if (!strcmp(command, "rate")) { s->active.head[a].num = (uint32_t)b; s->active.head[a].den = (uint32_t)c; }
    else if (!strcmp(command, "available")) s->target[a].available = b;
    else if (!strcmp(command, "fail")) s->fail = (uint32_t)a;
    else if (!strcmp(command, "clip")) s->clipped = 1;
    else if (!strcmp(command, "reboot")) { s->luid[0] = 0x00000003000F1111LL; s->luid[1] = 0x000E2222LL; }
    else if (!strcmp(command, "show")) show();
    else return 2;
    return 0;
}
#endif
