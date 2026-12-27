/*
 * A stand-in for a camera, for tests/camera.rs: `ioctl` in the place of the
 * C library's (LD_PRELOAD), answering for the files `video0` and up in the
 * directory SCHATTER_V4L2_DIR as the kernel's driver of a USB camera would.
 * No camera is needed, and none is used: a node is an ordinary file, and the
 * memory the program maps of it is what this writes the pictures into.
 *
 * It is built against the kernel's own header, so a structure laid out
 * wrongly, or a call with another number, is found by a C compiler's idea of
 * them. What it finds wrong it writes to the file named by V4L2_LOG, one
 * line each, and fails the call. V4L2_STAND_IN chooses how it behaves:
 *   yuyv       320x240 raw, and a row is longer than its pixels
 *   mjpg       the pictures are the file V4L2_JPEG, 32x16
 *   busy       another program has it
 *   unplugged  gone after three pictures
 *   damaged    two of three pictures are marked as broken, or cut short
 * It is one program's at a time, and one open file's: choosing a format takes
 * it, as the kernel's driver of USB cameras does, and closing it gives it back.
 * video1 is the second node such a camera has, which gives no pictures.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/videodev2.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#define BUFFERS 4
#define SLOT (1 << 20)
#define PAD 32

static uint32_t width, height, format, stride;
static int owner = -1;
static int queued[BUFFERS], order[BUFFERS], waiting, streaming, given;

static void say(const char *what, long value) {
  FILE *log = fopen(getenv("V4L2_LOG"), "a");
  if (!log) return;
  fprintf(log, "%s %ld\n", what, value);
  fclose(log);
}

static int wrong(const char *what, long value) {
  char line[200];
  snprintf(line, sizeof line, "wrong: %s", what);
  say(line, value);
  errno = EINVAL;
  return -1;
}

static int is(const char *mode) { return strcmp(getenv("V4L2_STAND_IN"), mode) == 0; }

/* The number of the node behind `fd`, or -1 for any other file. */
static int node(int fd) {
  const char *dir = getenv("SCHATTER_V4L2_DIR");
  char link[64], path[4096];
  int n;
  if (!dir) return -1;
  snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
  ssize_t len = readlink(link, path, sizeof path - 1);
  if (len < 0) return -1;
  path[len] = 0;
  const char *name = strrchr(path, '/');
  return strncmp(path, dir, strlen(dir)) == 0 && name && sscanf(name, "/video%d", &n) == 1 ? n : -1;
}

static int fail(int why) {
  errno = why;
  return -1;
}

static uint32_t offered(void) { return is("mjpg") ? V4L2_PIX_FMT_MJPEG : V4L2_PIX_FMT_YUYV; }

/* A picture into the memory of buffer `n`; its bytes. */
static uint32_t paint(int fd, int n) {
  static uint8_t data[SLOT];
  uint32_t len = 0;
  if (is("mjpg")) {
    int from = open(getenv("V4L2_JPEG"), O_RDONLY);
    len = read(from, data, sizeof data);
    close(from);
  } else {
    /* Red on the left, blue on the right; the first row says which picture it is. */
    for (uint32_t y = 0; y < height; y++)
      for (uint32_t x = 0; x < width; x += 2) {
        uint8_t *px = data + y * stride + x * 2;
        int left = x < width / 2;
        px[0] = px[2] = y == 0 ? 16 + given * 20 : left ? 81 : 41;
        px[1] = y < 2 ? 128 : left ? 90 : 240;
        px[3] = y < 2 ? 128 : left ? 240 : 110;
      }
    len = stride * height;
  }
  if (pwrite(fd, data, len, (off_t)n * SLOT) != (ssize_t)len) wrong("no room", len);
  return len;
}

static int answer(int fd, int at, unsigned long call, void *arg) {
  switch (call) {
    case VIDIOC_QUERYCAP: {
      struct v4l2_capability *c = arg;
      memset(c, 0, sizeof *c);
      strcpy((char *)c->driver, "stand-in");
      strcpy((char *)c->card, "Stand-in Camera\n");
      strcpy((char *)c->bus_info, "usb-0000:00:14.0-1");
      c->device_caps = V4L2_CAP_STREAMING | (at == 0 ? V4L2_CAP_VIDEO_CAPTURE : V4L2_CAP_META_CAPTURE);
      c->capabilities = c->device_caps | V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_DEVICE_CAPS;
      return 0;
    }
    case VIDIOC_ENUM_FMT: {
      struct v4l2_fmtdesc *f = arg;
      if (at != 0) return wrong("asked the second node for its formats", at);
      if (f->type != V4L2_BUF_TYPE_VIDEO_CAPTURE) return wrong("type of ENUM_FMT", f->type);
      if (f->index > 1) return fail(EINVAL);
      /* One nobody here reads comes first. */
      f->pixelformat = f->index == 0 ? V4L2_PIX_FMT_GREY : offered();
      return 0;
    }
    case VIDIOC_ENUM_FRAMESIZES: {
      struct v4l2_frmsizeenum *s = arg;
      if (s->pixel_format != offered()) return wrong("format of ENUM_FRAMESIZES", s->pixel_format);
      if (s->index > 1) return fail(EINVAL);
      s->type = V4L2_FRMSIZE_TYPE_DISCRETE;
      s->discrete.width = is("mjpg") ? 32 : s->index ? 1280 : 320;
      s->discrete.height = is("mjpg") ? 16 : s->index ? 960 : 240;
      return 0;
    }
    case VIDIOC_ENUM_FRAMEINTERVALS: {
      struct v4l2_frmivalenum *i = arg;
      if (i->index > 0) return fail(EINVAL);
      i->type = V4L2_FRMIVAL_TYPE_DISCRETE;
      i->discrete.numerator = 1;
      /* The large one is slow, as over USB. */
      i->discrete.denominator = i->width == 1280 ? 5 : 30;
      return 0;
    }
    case VIDIOC_S_FMT: {
      struct v4l2_format *f = arg;
      if (is("busy")) return fail(EBUSY);
      if (owner >= 0 && owner != fd) {
        say("busy", fd);
        return fail(EBUSY);
      }
      owner = fd;
      if (f->type != V4L2_BUF_TYPE_VIDEO_CAPTURE) return wrong("type of S_FMT", f->type);
      if (f->fmt.pix.pixelformat != offered()) return wrong("format of S_FMT", f->fmt.pix.pixelformat);
      width = f->fmt.pix.width;
      height = f->fmt.pix.height;
      format = f->fmt.pix.pixelformat;
      stride = is("mjpg") ? 0 : width * 2 + PAD;
      f->fmt.pix.bytesperline = stride;
      f->fmt.pix.sizeimage = SLOT;
      say("width", width);
      return 0;
    }
    case VIDIOC_S_PARM: {
      struct v4l2_streamparm *p = arg;
      if (p->type != V4L2_BUF_TYPE_VIDEO_CAPTURE) return wrong("type of S_PARM", p->type);
      if (p->parm.capture.timeperframe.numerator != 1) return wrong("seconds of S_PARM", p->parm.capture.timeperframe.numerator);
      say("fps", p->parm.capture.timeperframe.denominator);
      return 0;
    }
    case VIDIOC_REQBUFS: {
      struct v4l2_requestbuffers *r = arg;
      if (r->type != V4L2_BUF_TYPE_VIDEO_CAPTURE || r->memory != V4L2_MEMORY_MMAP) return wrong("REQBUFS", r->type);
      if (r->count != BUFFERS) return wrong("buffers asked for", r->count);
      return ftruncate(fd, (off_t)BUFFERS * SLOT);
    }
    case VIDIOC_QUERYBUF: {
      struct v4l2_buffer *b = arg;
      if (b->type != V4L2_BUF_TYPE_VIDEO_CAPTURE || b->memory != V4L2_MEMORY_MMAP || b->index >= BUFFERS)
        return wrong("QUERYBUF", b->index);
      b->length = SLOT;
      b->m.offset = b->index * SLOT;
      return 0;
    }
    case VIDIOC_QBUF: {
      struct v4l2_buffer *b = arg;
      if (b->type != V4L2_BUF_TYPE_VIDEO_CAPTURE || b->memory != V4L2_MEMORY_MMAP || b->index >= BUFFERS)
        return wrong("QBUF", b->index);
      if (queued[b->index]) return wrong("a buffer given back twice", b->index);
      queued[b->index] = 1;
      order[waiting++] = b->index;
      return 0;
    }
    case VIDIOC_DQBUF: {
      struct v4l2_buffer *b = arg;
      if (b->type != V4L2_BUF_TYPE_VIDEO_CAPTURE || b->memory != V4L2_MEMORY_MMAP) return wrong("DQBUF", b->type);
      if (!streaming) return wrong("DQBUF of a camera that is off", 0);
      if (is("unplugged") && given >= 3) return fail(ENODEV);
      /* Two pictures wait at every other look, none at the ones between. */
      static int calls;
      if (calls++ % 4 >= 2 || !waiting) return fail(EAGAIN);
      int n = order[0];
      memmove(order, order + 1, sizeof order - sizeof order[0]);
      waiting--;
      queued[n] = 0;
      given++;
      b->index = n;
      b->bytesused = paint(fd, n);
      /* The newest of two that wait is what is read: of those, two in three. */
      if (is("damaged") && given % 6 == 0) b->bytesused /= 2;
      if (is("damaged") && given % 6 == 2) b->flags |= V4L2_BUF_FLAG_ERROR;
      return 0;
    }
    case VIDIOC_STREAMON:
      if (*(int *)arg != V4L2_BUF_TYPE_VIDEO_CAPTURE) return wrong("STREAMON", *(int *)arg);
      if (waiting != BUFFERS) return wrong("buffers that wait at the start", waiting);
      streaming = 1;
      return 0;
    case VIDIOC_STREAMOFF:
      if (*(int *)arg != V4L2_BUF_TYPE_VIDEO_CAPTURE) return wrong("STREAMOFF", *(int *)arg);
      /* Turned off, it lets go of every buffer it was given. */
      streaming = waiting = 0;
      memset(queued, 0, sizeof queued);
      say("off after", given);
      return 0;
  }
  return wrong("a call there is not", call);
}

int close(int fd) {
  static int (*real)(int);
  if (!real) real = (int (*)(int))dlsym(RTLD_NEXT, "close");
  if (fd >= 0 && fd == owner) owner = -1;
  return real(fd);
}

int ioctl(int fd, unsigned long call, ...) {
  va_list args;
  va_start(args, call);
  void *arg = va_arg(args, void *);
  va_end(args);
  int at = getenv("V4L2_STAND_IN") ? node(fd) : -1;
  if (at >= 0) return answer(fd, at, call & 0xffffffff, arg);
  static int (*real)(int, unsigned long, ...);
  if (!real) real = (int (*)(int, unsigned long, ...))dlsym(RTLD_NEXT, "ioctl");
  return real(fd, call, arg);
}
