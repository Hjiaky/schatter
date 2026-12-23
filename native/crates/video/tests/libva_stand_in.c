/*
 * A stand-in for libva and a driver, for tests/encoders.rs: built against
 * libva's own headers and put where the program finds it as libva.so.2 and
 * libva-drm.so.2. No graphics card is needed, and none is used.
 *
 * It holds what it is handed against the headers (so a structure laid out
 * wrongly, or an argument in the wrong place, is found by a C compiler's
 * idea of them) and against what a driver may expect of an H.264 encode:
 * which buffers come with which picture, which picture refers to which.
 * It answers as a driver would that codes every macroblock as its samples
 * (I_PCM) behind the headers it was given, so that what was put into a
 * surface comes out of a decoder as it went in.
 *
 * What it finds wrong it writes to the file named by VA_STAND_IN_LOG, one
 * line each, and fails the call. VA_STAND_IN chooses how it behaves:
 *   put      surfaces are not handed out (vaDeriveImage fails)
 *   nosync   no vaSyncBuffer
 *   fail3    the fourth picture and those after it are not encoded
 *   huge     every picture comes back larger than a frame may be
 *   nosets   the parameter sets are left out of a keyframe
 *   sets     its own parameter set stands in front of a keyframe, without
 *            colours
 *   filler   filler and a delimiter stand around every picture
 *   skip2    the third picture is left out
 */
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <va/va.h>
#include <va/va_drm.h>
#include <va/va_enc_h264.h>

#define MAX_SURFACES 8
#define MAX_BUFFERS 64
#define MAX_IMAGES 4
#define PITCH_EXTRA 24

struct surface {
    int used;
    unsigned w, h, pitch;
    uint8_t *data; /* NV12 */
};

struct buffer {
    int used;
    VABufferType type;
    size_t size;
    uint8_t *data;
    int image; /* the image it belongs to, or -1 */
};

struct image {
    int used;
    int surface; /* derived from, or -1 for one of its own */
    unsigned w, h, pitch;
    uint8_t *data;
    VABufferID buf;
};

static struct {
    int started, config, context;
    struct surface surfaces[MAX_SURFACES];
    struct buffer buffers[MAX_BUFFERS];
    struct image images[MAX_IMAGES];
    unsigned ctx_w, ctx_h;
    /* The picture being put together. */
    int in_picture;
    VASurfaceID target;
    int have_seq, have_pic, have_slice, have_rc, have_hrd, have_fr;
    VAEncSequenceParameterBufferH264 seq;
    VAEncPictureParameterBufferH264 pic;
    VAEncSliceParameterBufferH264 slice;
    VAEncMiscParameterRateControl rc;
    VAEncMiscParameterFrameRate fr;
    VAEncMiscParameterHRD hrd;
    int pending; /* the type of packed header whose data comes next */
    unsigned pending_bits;
    uint8_t sets[256];
    size_t sets_len;
    uint8_t header[64];
    unsigned header_bits;
    /* What went before. */
    int pictures;
    int have_ref;
    VASurfaceID ref;
    unsigned ref_frame_num;
    unsigned last_idr_id;
    int sequence_seen;
    /* The encoded picture. */
    uint8_t *coded;
    size_t coded_cap;
    VACodedBufferSegment segments[2];
} S;

static int mode(const char *name)
{
    const char *m = getenv("VA_STAND_IN");
    return m && strcmp(m, name) == 0;
}

static VAStatus wrong(const char *format, ...)
{
    const char *path = getenv("VA_STAND_IN_LOG");
    FILE *f = path ? fopen(path, "a") : NULL;
    va_list args;
    va_start(args, format);
    if (f) {
        fputs("wrong: ", f);
        vfprintf(f, format, args);
        fputc('\n', f);
        fclose(f);
    }
    va_end(args);
    return VA_STATUS_ERROR_INVALID_PARAMETER;
}

static void note(const char *format, ...)
{
    const char *path = getenv("VA_STAND_IN_LOG");
    FILE *f = path ? fopen(path, "a") : NULL;
    va_list args;
    va_start(args, format);
    if (f) {
        vfprintf(f, format, args);
        fputc('\n', f);
        fclose(f);
    }
    va_end(args);
}

#define REQUIRE(what) \
    do { \
        if (!(what)) \
            return wrong("%s: %s", __func__, #what); \
    } while (0)

/* The display: a word both copies of this file know (it is loaded twice,
 * as libva and as libva-drm), and nothing that is ever looked into. */
#define DISPLAY ((VADisplay)(uintptr_t)0x5c4a77e0)

static int dpy_ok(VADisplay dpy) { return dpy == DISPLAY; }

static struct surface *surface(VASurfaceID id)
{
    return id < MAX_SURFACES && S.surfaces[id].used ? &S.surfaces[id] : NULL;
}

static struct buffer *buffer(VABufferID id)
{
    return id < MAX_BUFFERS && S.buffers[id].used ? &S.buffers[id] : NULL;
}

VADisplay vaGetDisplayDRM(int fd)
{
    return fd >= 0 ? DISPLAY : NULL;
}

VAMessageCallback vaSetErrorCallback(VADisplay dpy, VAMessageCallback callback, void *context)
{
    (void)dpy, (void)callback, (void)context;
    return NULL;
}

VAMessageCallback vaSetInfoCallback(VADisplay dpy, VAMessageCallback callback, void *context)
{
    (void)dpy;
    /* A driver has something to say when it starts. */
    if (callback)
        callback(context, "libva stand-in: no graphics card is used\n");
    return NULL;
}

VAStatus vaInitialize(VADisplay dpy, int *major, int *minor)
{
    REQUIRE(dpy_ok(dpy) && major && minor);
    *major = VA_MAJOR_VERSION;
    *minor = VA_MINOR_VERSION;
    S.started = 1;
    return VA_STATUS_SUCCESS;
}

VAStatus vaTerminate(VADisplay dpy)
{
    int i, left = 0;
    REQUIRE(dpy_ok(dpy));
    for (i = 0; i < MAX_BUFFERS; i++)
        left += S.buffers[i].used;
    for (i = 0; i < MAX_SURFACES; i++)
        left += S.surfaces[i].used;
    for (i = 0; i < MAX_IMAGES; i++)
        left += S.images[i].used;
    left += S.config + S.context;
    if (left)
        wrong("vaTerminate: %d things were not destroyed", left);
    note("ended after %d pictures", S.pictures);
    S.started = 0;
    return VA_STATUS_SUCCESS;
}

const char *vaErrorStr(VAStatus status)
{
    return status == VA_STATUS_SUCCESS ? "success" : "the stand-in says no";
}

int vaMaxNumEntrypoints(VADisplay dpy)
{
    (void)dpy;
    return 4;
}

VAStatus vaQueryConfigEntrypoints(VADisplay dpy, VAProfile profile, VAEntrypoint *list, int *count)
{
    REQUIRE(dpy_ok(dpy) && S.started && list && count);
    if (profile != VAProfileH264ConstrainedBaseline)
        return VA_STATUS_ERROR_UNSUPPORTED_PROFILE;
    list[0] = VAEntrypointVLD;
    list[1] = VAEntrypointEncSlice;
    *count = 2;
    return VA_STATUS_SUCCESS;
}

VAStatus vaGetConfigAttributes(VADisplay dpy, VAProfile profile, VAEntrypoint entrypoint,
                               VAConfigAttrib *attribs, int count)
{
    int i;
    REQUIRE(dpy_ok(dpy) && S.started && attribs);
    REQUIRE(profile == VAProfileH264ConstrainedBaseline && entrypoint == VAEntrypointEncSlice);
    for (i = 0; i < count; i++) {
        switch (attribs[i].type) {
        case VAConfigAttribRTFormat:
            attribs[i].value = VA_RT_FORMAT_YUV420 | VA_RT_FORMAT_YUV422;
            break;
        case VAConfigAttribRateControl:
            attribs[i].value = VA_RC_CQP | VA_RC_CBR | VA_RC_VBR;
            break;
        case VAConfigAttribEncPackedHeaders:
            attribs[i].value = VA_ENC_PACKED_HEADER_SEQUENCE | VA_ENC_PACKED_HEADER_PICTURE |
                               VA_ENC_PACKED_HEADER_SLICE | VA_ENC_PACKED_HEADER_MISC;
            break;
        default:
            attribs[i].value = VA_ATTRIB_NOT_SUPPORTED;
        }
    }
    return VA_STATUS_SUCCESS;
}

VAStatus vaCreateConfig(VADisplay dpy, VAProfile profile, VAEntrypoint entrypoint,
                        VAConfigAttrib *attribs, int count, VAConfigID *id)
{
    int i, format = 0, rate = 0, packed = 0;
    REQUIRE(dpy_ok(dpy) && S.started && attribs && id && !S.config);
    REQUIRE(profile == VAProfileH264ConstrainedBaseline && entrypoint == VAEntrypointEncSlice);
    for (i = 0; i < count; i++) {
        if (attribs[i].type == VAConfigAttribRTFormat)
            format = attribs[i].value == VA_RT_FORMAT_YUV420;
        if (attribs[i].type == VAConfigAttribRateControl)
            rate = attribs[i].value == VA_RC_VBR;
        if (attribs[i].type == VAConfigAttribEncPackedHeaders)
            packed = attribs[i].value == (VA_ENC_PACKED_HEADER_SEQUENCE | VA_ENC_PACKED_HEADER_SLICE);
    }
    REQUIRE(format && rate && packed);
    S.config = 1;
    *id = 7;
    return VA_STATUS_SUCCESS;
}

VAStatus vaDestroyConfig(VADisplay dpy, VAConfigID id)
{
    REQUIRE(dpy_ok(dpy) && S.config && id == 7 && !S.context);
    S.config = 0;
    return VA_STATUS_SUCCESS;
}

VAStatus vaCreateSurfaces(VADisplay dpy, unsigned format, unsigned width, unsigned height,
                          VASurfaceID *ids, unsigned count, VASurfaceAttrib *attribs,
                          unsigned num_attribs)
{
    unsigned i, n = 0;
    REQUIRE(dpy_ok(dpy) && S.started && ids);
    REQUIRE(format == VA_RT_FORMAT_YUV420);
    REQUIRE(width && height && width % 16 == 0 && height % 16 == 0);
    REQUIRE(width <= 4096 && height <= 4096);
    REQUIRE(num_attribs == 1 && attribs);
    REQUIRE(attribs[0].type == VASurfaceAttribPixelFormat);
    REQUIRE(attribs[0].flags == VA_SURFACE_ATTRIB_SETTABLE);
    REQUIRE(attribs[0].value.type == VAGenericValueTypeInteger);
    REQUIRE(attribs[0].value.value.i == VA_FOURCC_NV12);
    for (i = 0; i < MAX_SURFACES && n < count; i++) {
        struct surface *s = &S.surfaces[i];
        if (s->used)
            continue;
        s->used = 1;
        s->w = width;
        s->h = height;
        s->pitch = width + PITCH_EXTRA;
        s->data = malloc((size_t)s->pitch * height * 3 / 2);
        /* What is not written shows: no picture is this grey. */
        memset(s->data, 0x5a, (size_t)s->pitch * height * 3 / 2);
        ids[n++] = i;
    }
    REQUIRE(n == count);
    return VA_STATUS_SUCCESS;
}

VAStatus vaDestroySurfaces(VADisplay dpy, VASurfaceID *ids, int count)
{
    int i;
    REQUIRE(dpy_ok(dpy) && ids && !S.context);
    for (i = 0; i < count; i++) {
        struct surface *s = surface(ids[i]);
        REQUIRE(s);
        free(s->data);
        memset(s, 0, sizeof *s);
    }
    return VA_STATUS_SUCCESS;
}

VAStatus vaCreateContext(VADisplay dpy, VAConfigID config, int width, int height, int flag,
                         VASurfaceID *targets, int count, VAContextID *id)
{
    int i;
    REQUIRE(dpy_ok(dpy) && S.config && config == 7 && !S.context && id);
    REQUIRE(flag == VA_PROGRESSIVE);
    REQUIRE(count == 3 && targets);
    for (i = 0; i < count; i++) {
        struct surface *s = surface(targets[i]);
        REQUIRE(s && (int)s->w == width && (int)s->h == height);
    }
    S.ctx_w = width;
    S.ctx_h = height;
    S.context = 1;
    S.pictures = 0;
    S.have_ref = 0;
    S.sequence_seen = 0;
    S.last_idr_id = 0xffff;
    *id = 9;
    return VA_STATUS_SUCCESS;
}

VAStatus vaDestroyContext(VADisplay dpy, VAContextID id)
{
    int i;
    REQUIRE(dpy_ok(dpy) && S.context && id == 9);
    for (i = 0; i < MAX_BUFFERS; i++)
        REQUIRE(!S.buffers[i].used || S.buffers[i].image >= 0);
    S.context = 0;
    return VA_STATUS_SUCCESS;
}

static int new_buffer(VABufferType type, size_t size, const void *data)
{
    int i;
    for (i = 0; i < MAX_BUFFERS; i++) {
        struct buffer *b = &S.buffers[i];
        if (b->used)
            continue;
        b->used = 1;
        b->type = type;
        b->size = size;
        b->image = -1;
        b->data = calloc(1, size ? size : 1);
        if (data)
            memcpy(b->data, data, size);
        return i;
    }
    return -1;
}

VAStatus vaCreateBuffer(VADisplay dpy, VAContextID context, VABufferType type, unsigned size,
                        unsigned count, void *data, VABufferID *id)
{
    int made, i, params = 0;
    REQUIRE(dpy_ok(dpy) && S.context && context == 9 && id && count == 1);
    if (type == VAEncCodedBufferType) {
        REQUIRE(!data && !S.coded);
        /* What FFmpeg asks for, which is what drivers are tried with. */
        REQUIRE(size >= 3 * S.ctx_w * S.ctx_h);
        S.coded_cap = size;
        S.coded = malloc(size);
    } else {
        REQUIRE(data && size);
        /* The parameters of one picture, and no more, at a time. */
        for (i = 0; i < MAX_BUFFERS; i++)
            params += S.buffers[i].used && S.buffers[i].type != VAEncCodedBufferType &&
                      S.buffers[i].image < 0;
        REQUIRE(params < 12);
    }
    made = new_buffer(type, type == VAEncCodedBufferType ? 0 : size, data);
    REQUIRE(made >= 0);
    *id = made;
    return VA_STATUS_SUCCESS;
}

VAStatus vaDestroyBuffer(VADisplay dpy, VABufferID id)
{
    struct buffer *b = buffer(id);
    REQUIRE(dpy_ok(dpy) && b && b->image < 0 && !S.in_picture);
    if (b->type == VAEncCodedBufferType) {
        free(S.coded);
        S.coded = NULL;
    }
    free(b->data);
    memset(b, 0, sizeof *b);
    return VA_STATUS_SUCCESS;
}

VAStatus vaMapBuffer(VADisplay dpy, VABufferID id, void **out)
{
    struct buffer *b = buffer(id);
    REQUIRE(dpy_ok(dpy) && b && out);
    if (b->type == VAEncCodedBufferType)
        *out = S.segments;
    else if (b->image >= 0)
        *out = S.images[b->image].data;
    else
        *out = b->data;
    return VA_STATUS_SUCCESS;
}

VAStatus vaUnmapBuffer(VADisplay dpy, VABufferID id)
{
    REQUIRE(dpy_ok(dpy) && buffer(id));
    return VA_STATUS_SUCCESS;
}

static int new_image(int from, unsigned w, unsigned h, unsigned pitch, uint8_t *data, VAImage *out)
{
    int i;
    for (i = 0; i < MAX_IMAGES; i++) {
        struct image *im = &S.images[i];
        int buf;
        if (im->used)
            continue;
        buf = new_buffer(VAImageBufferType, 0, NULL);
        if (buf < 0)
            return -1;
        S.buffers[buf].image = i;
        im->used = 1;
        im->surface = from;
        im->w = w;
        im->h = h;
        im->pitch = pitch;
        im->data = data;
        im->buf = buf;
        memset(out, 0, sizeof *out);
        out->image_id = 40 + i;
        out->format.fourcc = VA_FOURCC_NV12;
        out->format.bits_per_pixel = 12;
        out->buf = buf;
        out->width = w;
        out->height = h;
        out->data_size = pitch * h * 3 / 2;
        out->num_planes = 2;
        out->pitches[0] = out->pitches[1] = pitch;
        out->offsets[0] = 0;
        out->offsets[1] = pitch * h;
        return i;
    }
    return -1;
}

VAStatus vaDeriveImage(VADisplay dpy, VASurfaceID id, VAImage *image)
{
    struct surface *s = surface(id);
    REQUIRE(dpy_ok(dpy) && s && image);
    if (mode("put"))
        return VA_STATUS_ERROR_OPERATION_FAILED;
    REQUIRE(new_image(id, s->w, s->h, s->pitch, s->data, image) >= 0);
    return VA_STATUS_SUCCESS;
}

int vaMaxNumImageFormats(VADisplay dpy)
{
    (void)dpy;
    return 3;
}

VAStatus vaQueryImageFormats(VADisplay dpy, VAImageFormat *list, int *count)
{
    REQUIRE(dpy_ok(dpy) && list && count);
    memset(list, 0, 2 * sizeof *list);
    list[0].fourcc = VA_FOURCC_I420;
    list[1].fourcc = VA_FOURCC_NV12;
    list[1].bits_per_pixel = 12;
    *count = 2;
    return VA_STATUS_SUCCESS;
}

VAStatus vaCreateImage(VADisplay dpy, VAImageFormat *format, int width, int height, VAImage *image)
{
    unsigned pitch = width + 8;
    REQUIRE(dpy_ok(dpy) && format && image);
    REQUIRE(format->fourcc == VA_FOURCC_NV12 && format->bits_per_pixel == 12);
    REQUIRE(width == (int)S.ctx_w && height == (int)S.ctx_h);
    REQUIRE(new_image(-1, width, height, pitch, malloc((size_t)pitch * height * 3 / 2), image) >= 0);
    return VA_STATUS_SUCCESS;
}

VAStatus vaDestroyImage(VADisplay dpy, VAImageID id)
{
    struct image *im;
    REQUIRE(dpy_ok(dpy) && id >= 40 && id < 40 + MAX_IMAGES && S.images[id - 40].used);
    im = &S.images[id - 40];
    if (im->surface < 0)
        free(im->data);
    free(S.buffers[im->buf].data);
    memset(&S.buffers[im->buf], 0, sizeof S.buffers[0]);
    memset(im, 0, sizeof *im);
    return VA_STATUS_SUCCESS;
}

VAStatus vaPutImage(VADisplay dpy, VASurfaceID id, VAImageID image, int sx, int sy, unsigned sw,
                    unsigned sh, int dx, int dy, unsigned dw, unsigned dh)
{
    struct surface *s = surface(id);
    struct image *im;
    unsigned row;
    REQUIRE(dpy_ok(dpy) && s && image >= 40 && image < 40 + MAX_IMAGES);
    im = &S.images[image - 40];
    REQUIRE(im->used && im->surface < 0);
    REQUIRE(sx == 0 && sy == 0 && dx == 0 && dy == 0);
    REQUIRE(sw == s->w && sh == s->h && dw == s->w && dh == s->h && im->w == s->w && im->h == s->h);
    for (row = 0; row < s->h * 3 / 2; row++)
        memcpy(s->data + (size_t)row * s->pitch, im->data + (size_t)row * im->pitch, s->w);
    return VA_STATUS_SUCCESS;
}

VAStatus vaBeginPicture(VADisplay dpy, VAContextID context, VASurfaceID target)
{
    REQUIRE(dpy_ok(dpy) && S.context && context == 9 && !S.in_picture && surface(target));
    S.in_picture = 1;
    S.target = target;
    S.have_seq = S.have_pic = S.have_slice = S.have_rc = S.have_hrd = S.have_fr = 0;
    S.pending = 0;
    S.sets_len = 0;
    S.header_bits = 0;
    return VA_STATUS_SUCCESS;
}

VAStatus vaRenderPicture(VADisplay dpy, VAContextID context, VABufferID *ids, int count)
{
    int i;
    REQUIRE(dpy_ok(dpy) && S.context && context == 9 && S.in_picture && ids);
    for (i = 0; i < count; i++) {
        struct buffer *b = buffer(ids[i]);
        REQUIRE(b);
        if (S.pending) {
            /* The bytes of a packed header follow what describes them. */
            REQUIRE(b->type == VAEncPackedHeaderDataBufferType);
            REQUIRE(b->size == (S.pending_bits + 7) / 8);
            if (S.pending == VAEncPackedHeaderSequence) {
                REQUIRE(b->size <= sizeof S.sets && S.pending_bits % 8 == 0);
                memcpy(S.sets, b->data, b->size);
                S.sets_len = b->size;
            } else {
                REQUIRE(b->size <= sizeof S.header && !S.header_bits);
                memcpy(S.header, b->data, b->size);
                S.header_bits = S.pending_bits;
            }
            S.pending = 0;
            continue;
        }
        switch (b->type) {
        case VAEncSequenceParameterBufferType:
            REQUIRE(b->size == sizeof S.seq && !S.have_seq && !S.have_pic);
            memcpy(&S.seq, b->data, sizeof S.seq);
            S.have_seq = 1;
            break;
        case VAEncPictureParameterBufferType:
            REQUIRE(b->size == sizeof S.pic && !S.have_pic);
            memcpy(&S.pic, b->data, sizeof S.pic);
            S.have_pic = 1;
            break;
        case VAEncSliceParameterBufferType:
            REQUIRE(b->size == sizeof S.slice && !S.have_slice && S.have_pic);
            memcpy(&S.slice, b->data, sizeof S.slice);
            S.have_slice = 1;
            break;
        case VAEncMiscParameterBufferType: {
            VAEncMiscParameterBuffer *misc = (VAEncMiscParameterBuffer *)b->data;
            REQUIRE(b->size > sizeof *misc);
            switch (misc->type) {
            case VAEncMiscParameterTypeRateControl:
                REQUIRE(b->size == sizeof *misc + sizeof S.rc);
                memcpy(&S.rc, misc->data, sizeof S.rc);
                S.have_rc = 1;
                break;
            case VAEncMiscParameterTypeHRD:
                REQUIRE(b->size == sizeof *misc + sizeof S.hrd);
                memcpy(&S.hrd, misc->data, sizeof S.hrd);
                S.have_hrd = 1;
                break;
            case VAEncMiscParameterTypeFrameRate:
                REQUIRE(b->size == sizeof *misc + sizeof S.fr);
                memcpy(&S.fr, misc->data, sizeof S.fr);
                S.have_fr = 1;
                break;
            default:
                return wrong("a misc parameter of type %d", (int)misc->type);
            }
            break;
        }
        case VAEncPackedHeaderParameterBufferType: {
            VAEncPackedHeaderParameterBuffer *p = (VAEncPackedHeaderParameterBuffer *)b->data;
            REQUIRE(b->size == sizeof *p);
            REQUIRE(p->type == VAEncPackedHeaderSequence || p->type == VAEncPackedHeaderSlice);
            REQUIRE(p->has_emulation_bytes == 1 && p->bit_length > 40);
            S.pending = p->type;
            S.pending_bits = p->bit_length;
            break;
        }
        default:
            return wrong("a buffer of type %d", (int)b->type);
        }
    }
    return VA_STATUS_SUCCESS;
}

/* Bits behind the slice header. */
struct bits {
    uint8_t *at;
    size_t len;
    unsigned used; /* bits of the last byte, 0 when it is full */
};

static void put(struct bits *w, unsigned value, unsigned count)
{
    while (count--) {
        if (!w->used)
            w->at[w->len++] = 0;
        if (value >> count & 1)
            w->at[w->len - 1] |= 0x80 >> w->used;
        w->used = (w->used + 1) % 8;
    }
}

/* One macroblock of the surface as its samples. */
static void samples(struct bits *w, const struct surface *s, unsigned mx, unsigned my)
{
    unsigned row, col, plane;
    const uint8_t *chroma = s->data + (size_t)s->pitch * s->h;
    w->used = 0; /* pcm_alignment_zero_bit */
    for (row = 0; row < 16; row++) {
        memcpy(w->at + w->len, s->data + (size_t)(my * 16 + row) * s->pitch + mx * 16, 16);
        w->len += 16;
    }
    for (plane = 0; plane < 2; plane++)
        for (row = 0; row < 8; row++)
            for (col = 0; col < 8; col++)
                w->at[w->len++] = chroma[(size_t)(my * 8 + row) * s->pitch + (mx * 8 + col) * 2 + plane];
}

/* `from` behind `to`, with what could be read as a start code escaped. */
static size_t escaped(uint8_t *to, const uint8_t *from, size_t len, unsigned zeros)
{
    size_t i, n = 0;
    for (i = 0; i < len; i++) {
        if (zeros >= 2 && from[i] <= 3) {
            to[n++] = 3;
            zeros = 0;
        }
        zeros = from[i] ? 0 : zeros + 1;
        to[n++] = from[i];
    }
    return n;
}

VAStatus vaEndPicture(VADisplay dpy, VAContextID context)
{
    struct surface *in, *into;
    unsigned mbs_w, mbs_h, mx, my, idr, expect_frame_num;
    size_t n = 0, sets_at = 0, sets_len = 0, body_len;
    uint8_t *body;
    struct bits w;
    REQUIRE(dpy_ok(dpy) && S.context && context == 9 && S.in_picture);
    S.in_picture = 0;
    REQUIRE(S.have_pic && S.have_slice && !S.pending);
    REQUIRE(S.header_bits);
    in = surface(S.target);
    idr = S.pic.pic_fields.bits.idr_pic_flag;
    mbs_w = S.ctx_w / 16;
    mbs_h = S.ctx_h / 16;

    if (idr || !S.sequence_seen) {
        REQUIRE(idr && S.have_seq && S.sets_len);
        REQUIRE(S.seq.seq_parameter_set_id == 0 && S.seq.level_idc >= 31);
        REQUIRE(S.seq.intra_period > 1000 && S.seq.intra_idr_period == S.seq.intra_period);
        REQUIRE(S.seq.ip_period == 1 && S.seq.max_num_ref_frames == 1);
        REQUIRE(S.seq.bits_per_second >= 50000);
        REQUIRE(S.seq.picture_width_in_mbs == mbs_w && S.seq.picture_height_in_mbs == mbs_h);
        REQUIRE(S.seq.seq_fields.bits.chroma_format_idc == 1);
        REQUIRE(S.seq.seq_fields.bits.frame_mbs_only_flag == 1);
        REQUIRE(S.seq.seq_fields.bits.mb_adaptive_frame_field_flag == 0);
        REQUIRE(S.seq.seq_fields.bits.seq_scaling_matrix_present_flag == 0);
        REQUIRE(S.seq.seq_fields.bits.direct_8x8_inference_flag == 1);
        REQUIRE(S.seq.seq_fields.bits.log2_max_frame_num_minus4 == 4);
        REQUIRE(S.seq.seq_fields.bits.pic_order_cnt_type == 2);
        REQUIRE(S.seq.bit_depth_luma_minus8 == 0 && S.seq.bit_depth_chroma_minus8 == 0);
        REQUIRE(S.seq.frame_crop_left_offset == 0 && S.seq.frame_crop_top_offset == 0);
        REQUIRE(S.seq.frame_cropping_flag ==
                (S.seq.frame_crop_right_offset || S.seq.frame_crop_bottom_offset));
        REQUIRE(S.seq.frame_crop_right_offset < 8 && S.seq.frame_crop_bottom_offset < 8);
        REQUIRE(S.seq.vui_parameters_present_flag == 1);
        REQUIRE(S.seq.vui_fields.bits.bitstream_restriction_flag == 1);
        REQUIRE(S.seq.vui_fields.bits.timing_info_present_flag == 0);
        REQUIRE(S.seq.vui_fields.bits.aspect_ratio_info_present_flag == 0);
        REQUIRE(S.seq.vui_fields.bits.log2_max_mv_length_horizontal == 15);
        REQUIRE(S.seq.vui_fields.bits.log2_max_mv_length_vertical == 15);
        REQUIRE(S.seq.vui_fields.bits.motion_vectors_over_pic_boundaries_flag == 1);
        /* The rates come with every keyframe. */
        REQUIRE(S.have_rc && S.have_hrd && S.have_fr);
        S.sequence_seen = 1;
    } else {
        REQUIRE(!S.have_seq && !S.sets_len);
        /* Rates are said together or not at all. */
        REQUIRE(S.have_rc == S.have_hrd && S.have_rc == S.have_fr);
    }
    if (S.have_rc) {
        unsigned fps100 = (S.fr.framerate & 0xffff) * 100 / (S.fr.framerate >> 16 ? S.fr.framerate >> 16 : 1);
        REQUIRE(S.rc.bits_per_second >= 50000 && S.rc.bits_per_second <= 50000000);
        REQUIRE(S.rc.target_percentage == 100 && S.rc.window_size == 1000);
        REQUIRE(S.rc.rc_flags.value == 0 && S.rc.max_qp == 0 && S.rc.min_qp == 0);
        REQUIRE(S.hrd.buffer_size == S.rc.bits_per_second);
        REQUIRE(S.hrd.initial_buffer_fullness <= S.hrd.buffer_size);
        REQUIRE(S.fr.framerate_flags.value == 0 && fps100 >= 100 && fps100 <= 6000);
        note("rates %u bits at %u/100 a second, picture %d", S.rc.bits_per_second, fps100, S.pictures);
    }

    into = surface(S.pic.CurrPic.picture_id);
    REQUIRE(into && S.pic.CurrPic.picture_id != S.target && S.pic.CurrPic.flags == 0);
    REQUIRE(S.pic.CurrPic.TopFieldOrderCnt == S.pic.CurrPic.BottomFieldOrderCnt);
    REQUIRE(buffer(S.pic.coded_buf) && buffer(S.pic.coded_buf)->type == VAEncCodedBufferType);
    REQUIRE(S.pic.pic_parameter_set_id == 0 && S.pic.seq_parameter_set_id == 0);
    REQUIRE(S.pic.pic_init_qp == 26 && S.pic.last_picture == 0);
    REQUIRE(S.pic.num_ref_idx_l0_active_minus1 == 0 && S.pic.num_ref_idx_l1_active_minus1 == 0);
    REQUIRE(S.pic.chroma_qp_index_offset == 0 && S.pic.second_chroma_qp_index_offset == 0);
    REQUIRE(S.pic.pic_fields.bits.reference_pic_flag == 1);
    REQUIRE(S.pic.pic_fields.bits.entropy_coding_mode_flag == 0);
    REQUIRE(S.pic.pic_fields.bits.weighted_pred_flag == 0);
    REQUIRE(S.pic.pic_fields.bits.transform_8x8_mode_flag == 0);
    REQUIRE(S.pic.pic_fields.bits.deblocking_filter_control_present_flag == 0);
    REQUIRE((S.pic.pic_fields.value & ~3u) == 0);
    expect_frame_num = idr ? 0 : (S.ref_frame_num + 1) % 256;
    REQUIRE(S.pic.frame_num == expect_frame_num && S.pic.CurrPic.frame_idx == expect_frame_num);
    REQUIRE(S.slice.macroblock_address == 0 && S.slice.num_macroblocks == mbs_w * mbs_h);
    REQUIRE(S.slice.macroblock_info == VA_INVALID_ID && S.slice.pic_parameter_set_id == 0);
    REQUIRE(S.slice.slice_qp_delta == 0 && S.slice.disable_deblocking_filter_idc == 0);
    REQUIRE(S.slice.num_ref_idx_active_override_flag == 0 && S.slice.cabac_init_idc == 0);
    REQUIRE(S.slice.RefPicList1[0].picture_id == VA_INVALID_ID);
    REQUIRE(S.slice.RefPicList0[1].picture_id == VA_INVALID_ID);
    REQUIRE(S.slice.RefPicList0[31].flags == VA_PICTURE_H264_INVALID);
    REQUIRE(S.pic.ReferenceFrames[1].picture_id == VA_INVALID_ID);
    REQUIRE(S.pic.ReferenceFrames[15].flags == VA_PICTURE_H264_INVALID);
    if (idr) {
        REQUIRE(S.slice.slice_type == 2);
        REQUIRE(S.slice.idr_pic_id != S.last_idr_id);
        REQUIRE(S.pic.CurrPic.TopFieldOrderCnt == 0);
        REQUIRE(S.pic.ReferenceFrames[0].picture_id == VA_INVALID_ID);
        REQUIRE(S.pic.ReferenceFrames[0].flags == VA_PICTURE_H264_INVALID);
        REQUIRE(S.slice.RefPicList0[0].picture_id == VA_INVALID_ID);
        REQUIRE(S.header[4] == 0x65);
        S.last_idr_id = S.slice.idr_pic_id;
    } else {
        REQUIRE(S.slice.slice_type == 0 && S.have_ref);
        REQUIRE(S.pic.ReferenceFrames[0].picture_id == S.ref);
        REQUIRE(S.pic.ReferenceFrames[0].flags == VA_PICTURE_H264_SHORT_TERM_REFERENCE);
        REQUIRE(S.pic.ReferenceFrames[0].frame_idx == S.ref_frame_num);
        REQUIRE(S.pic.ReferenceFrames[0].TopFieldOrderCnt < S.pic.CurrPic.TopFieldOrderCnt);
        REQUIRE(S.slice.RefPicList0[0].picture_id == S.ref);
        REQUIRE(S.slice.RefPicList0[0].flags == VA_PICTURE_H264_SHORT_TERM_REFERENCE);
        REQUIRE(S.pic.CurrPic.picture_id != S.ref);
        REQUIRE(S.header[4] == 0x41);
    }
    REQUIRE(S.header[0] == 0 && S.header[1] == 0 && S.header[2] == 0 && S.header[3] == 1);

    if (mode("fail3") && S.pictures >= 3)
        return VA_STATUS_ERROR_ENCODING_ERROR;
    S.pictures++;

    /* The reconstruction: what was put in, since nothing is lost. */
    memcpy(into->data, in->data, (size_t)in->pitch * in->h * 3 / 2);
    S.have_ref = 1;
    S.ref = S.pic.CurrPic.picture_id;
    S.ref_frame_num = S.pic.frame_num;

    memset(S.segments, 0, sizeof S.segments);
    if (mode("skip2") && S.pictures == 3) {
        S.segments[0].buf = S.coded;
        return VA_STATUS_SUCCESS;
    }
    if (mode("huge")) {
        memset(S.coded, 0x55, S.coded_cap);
        S.segments[0].size = 5 * 1024 * 1024 < S.coded_cap ? 5 * 1024 * 1024 : S.coded_cap;
        S.segments[0].buf = S.coded;
        return VA_STATUS_SUCCESS;
    }

    if (mode("filler")) {
        static const uint8_t delimiter[] = {0, 0, 0, 1, 0x09, 0x10};
        memcpy(S.coded + n, delimiter, sizeof delimiter);
        n += sizeof delimiter;
    }
    if (idr && mode("sets")) {
        /* A parameter set of its own: baseline and 320x240, whatever the
         * picture's size, and without a word about colours. */
        static const uint8_t own[] = {0, 0, 0, 1, 0x67, 66, 0xc0, 31, 0x96, 0x54, 0x0a, 0x0f, 0x88};
        memcpy(S.coded + n, own, sizeof own);
        n += sizeof own;
    } else if (idr && !mode("nosets")) {
        sets_at = n;
        sets_len = S.sets_len;
        memcpy(S.coded + n, S.sets, S.sets_len);
        n += S.sets_len;
    }

    /* The slice: its header as it was handed over, then every macroblock
     * as its samples. In a picture that follows another each one says
     * first that none before it was skipped. */
    body = malloc((size_t)mbs_w * mbs_h * 400 + 64);
    memcpy(body, S.header + 5, (S.header_bits + 7) / 8 - 5);
    w.at = body;
    w.len = (S.header_bits + 7) / 8 - 5;
    w.used = S.header_bits % 8;
    for (my = 0; my < mbs_h; my++) {
        for (mx = 0; mx < mbs_w; mx++) {
            if (idr) {
                put(&w, 26, 9); /* mb_type ue(25): I_PCM */
            } else {
                put(&w, 1, 1);  /* mb_skip_run ue(0) */
                put(&w, 31, 9); /* mb_type ue(30): I_PCM in a P slice */
            }
            samples(&w, in, mx, my);
        }
    }
    put(&w, 1, 1); /* rbsp_stop_one_bit */
    body_len = w.len;
    memcpy(S.coded + n, S.header, 5);
    n += 5;
    n += escaped(S.coded + n, body, body_len, 0);
    free(body);
    if (mode("filler")) {
        static const uint8_t filler[] = {0, 0, 0, 1, 0x0c, 0xff, 0xff, 0xff, 0x80};
        memcpy(S.coded + n, filler, sizeof filler);
        n += sizeof filler;
    }
    REQUIRE(n <= S.coded_cap);

    /* A keyframe in two segments, the parameter sets in the first. */
    if (sets_len && sets_at == 0) {
        S.segments[0].size = sets_len;
        S.segments[0].buf = S.coded;
        S.segments[0].next = &S.segments[1];
        S.segments[1].size = n - sets_len;
        S.segments[1].buf = S.coded + sets_len;
    } else {
        S.segments[0].size = n;
        S.segments[0].buf = S.coded;
    }
    return VA_STATUS_SUCCESS;
}

VAStatus vaSyncSurface(VADisplay dpy, VASurfaceID target)
{
    REQUIRE(dpy_ok(dpy) && surface(target) && !S.in_picture);
    note("synced by surface");
    return VA_STATUS_SUCCESS;
}

VAStatus vaSyncBuffer(VADisplay dpy, VABufferID id, uint64_t timeout_ns)
{
    if (mode("nosync"))
        return VA_STATUS_ERROR_UNIMPLEMENTED;
    REQUIRE(dpy_ok(dpy) && buffer(id) && buffer(id)->type == VAEncCodedBufferType);
    REQUIRE(timeout_ns > 0 && timeout_ns != VA_TIMEOUT_INFINITE && !S.in_picture);
    return VA_STATUS_SUCCESS;
}
