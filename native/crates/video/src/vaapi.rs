//! H.264 from the graphics card, by way of VA-API (Linux: Intel and AMD).
//!
//! libva is opened when an encoder is asked for (`libva.so.2`,
//! `libva-drm.so.2`), not linked: a machine without it starts all the same
//! and encodes in software. The display is a render node (`/dev/dri/renderD*`),
//! so neither X11 nor Wayland has a part in it.
//!
//! What is written here follows `va/va.h` and `va/va_enc_h264.h` of libva
//! 2.20: the structures field for field (a test holds their sizes and
//! offsets against what a C compiler says of the headers), the numbers as
//! the headers define them. The order of the calls is the one FFmpeg
//! (`libavcodec/vaapi_encode.c`) and libva-utils (`encode/h264encode.c`)
//! use, which is what the drivers are tried with.
//!
//! The stream is this crate's (see [`crate::Encode`]): the parameter sets
//! and the slice headers are written in [`crate::headers`] and handed to
//! the driver where it takes them. What the driver gives back is not
//! trusted to be that stream. It is taken apart, held against what was
//! asked for, and anything else is an `Err`, after which a share goes on
//! in software.
//!
//! Bounds: three surfaces of the picture's size (one to fill, two that
//! take turns as the reference), one buffer for the encoded picture, at
//! most one image to fill a surface through; the buffers of a picture's
//! parameters are destroyed before the next picture. Nothing grows.

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::sync::OnceLock;

use libloading::Library;

use crate::codec::{MAX_BITRATE, MIN_BITRATE, checked_size};
use crate::headers::{self, Stream};
use crate::nal::{self, NAL_IDR, NAL_PARTITION_A, NAL_PARTITION_C, NAL_PPS, NAL_SLICE, NAL_SPS};
use crate::{Colour, Encode, I420, MAX_FRAME_BYTES};

type Display = *mut c_void;
type Status = c_int;
type Id = c_uint;

// From va.h. Enumerations are `int`s.
const STATUS_SUCCESS: Status = 0;
const STATUS_ERROR_UNIMPLEMENTED: Status = 0x14;
const STATUS_ERROR_TIMEDOUT: Status = 0x26;
const INVALID_ID: Id = 0xffff_ffff;
const PROFILE_H264_CONSTRAINED_BASELINE: c_int = 13;
const ENTRYPOINT_ENC_SLICE: c_int = 6;
const ENTRYPOINT_ENC_SLICE_LP: c_int = 8;
const ATTRIB_RT_FORMAT: c_int = 0;
const ATTRIB_RATE_CONTROL: c_int = 5;
const ATTRIB_ENC_PACKED_HEADERS: c_int = 10;
const ATTRIB_NOT_SUPPORTED: u32 = 0x8000_0000;
const RT_FORMAT_YUV420: u32 = 1;
const RC_CBR: u32 = 2;
const RC_VBR: u32 = 4;
const ENC_PACKED_HEADER_SEQUENCE: u32 = 1;
const ENC_PACKED_HEADER_SLICE: u32 = 4;
const SURFACE_ATTRIB_PIXEL_FORMAT: c_int = 1;
const SURFACE_ATTRIB_SETTABLE: u32 = 2;
const GENERIC_VALUE_INTEGER: c_int = 1;
const FOURCC_NV12: u32 = 0x3231_564e;
const PROGRESSIVE: c_int = 1;
const BUFFER_CODED: c_int = 21;
const BUFFER_SEQUENCE: c_int = 22;
const BUFFER_PICTURE: c_int = 23;
const BUFFER_SLICE: c_int = 24;
const BUFFER_PACKED_HEADER: c_int = 25;
const BUFFER_PACKED_HEADER_DATA: c_int = 26;
const BUFFER_MISC: c_int = 27;
const MISC_FRAME_RATE: u32 = 0;
const MISC_RATE_CONTROL: u32 = 1;
const MISC_HRD: u32 = 5;
const PACKED_HEADER_SEQUENCE: u32 = 1;
const PACKED_HEADER_SLICE: u32 = 3;
const PICTURE_INVALID: u32 = 1;
const PICTURE_SHORT_TERM_REFERENCE: u32 = 8;
const CODED_SLICE_OVERFLOW: u32 = 0x200;
const CODED_BAD_BITSTREAM: u32 = 0x8000;
/// `disable_bit_stuffing` of `rc_flags`.
const RC_FLAG_NO_STUFFING: u32 = 1 << 2;
// Bits of `seq_fields`, `vui_fields` and `pic_fields`, counted from the
// lowest as the compilers of every system libva runs on lay them out.
const SEQ_CHROMA_420: u32 = 1;
const SEQ_FRAME_MBS_ONLY: u32 = 1 << 2;
const SEQ_DIRECT_8X8_INFERENCE: u32 = 1 << 5;
const SEQ_LOG2_MAX_FRAME_NUM_MINUS4: u32 = 6;
const SEQ_PIC_ORDER_CNT_TYPE: u32 = 10;
const VUI_BITSTREAM_RESTRICTION: u32 = 1 << 2;
const VUI_LOG2_MAX_MV_LENGTH_HORIZONTAL: u32 = 3;
const VUI_LOG2_MAX_MV_LENGTH_VERTICAL: u32 = 8;
const VUI_MOTION_VECTORS_OVER_PIC_BOUNDARIES: u32 = 1 << 15;
const PIC_IDR: u32 = 1;
const PIC_REFERENCE: u32 = 1 << 1;

/// How long the graphics card has for a picture before the share does
/// without it, in nanoseconds.
const PATIENCE_NS: u64 = 2_000_000_000;
/// The most segments an encoded picture is read from.
const MAX_SEGMENTS: usize = 4096;
/// What the driver is told the distance between keyframes is. There are
/// none but those asked for; this is what its rate control plans with.
const KEYFRAME_DISTANCE: u32 = 0x7fff;
/// After this many pictures without one, a keyframe is made: the numbers
/// that order the pictures start again with it.
const MAX_RUN: u32 = 1 << 24;
/// The render nodes looked at, in this order: `/dev/dri/renderD128` and
/// the seven after it.
const NODES: std::ops::Range<u32> = 128..136;
/// The environment variable that names one render node to use instead,
/// for a machine with two cards.
const NODE_NAMED: &str = "SCHATTER_RENDER_NODE";

#[repr(C)]
#[derive(Clone, Copy)]
struct ConfigAttrib {
    kind: c_int,
    value: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
union GenericUnion {
    i: i32,
    p: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GenericValue {
    kind: c_int,
    value: GenericUnion,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SurfaceAttrib {
    kind: c_int,
    flags: u32,
    value: GenericValue,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ImageFormat {
    fourcc: u32,
    byte_order: u32,
    bits_per_pixel: u32,
    depth: u32,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
    alpha_mask: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Image {
    image_id: Id,
    format: ImageFormat,
    buf: Id,
    width: u16,
    height: u16,
    data_size: u32,
    num_planes: u32,
    pitches: [u32; 3],
    offsets: [u32; 3],
    num_palette_entries: i32,
    entry_bytes: i32,
    component_order: [i8; 4],
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CodedSegment {
    size: u32,
    bit_offset: u32,
    status: u32,
    reserved: u32,
    buf: *mut c_void,
    next: *mut c_void,
    va_reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PictureH264 {
    picture_id: Id,
    frame_idx: u32,
    flags: u32,
    top_field_order_cnt: i32,
    bottom_field_order_cnt: i32,
    va_reserved: [u32; 4],
}

impl PictureH264 {
    const NONE: Self = Self {
        picture_id: INVALID_ID,
        frame_idx: 0,
        flags: PICTURE_INVALID,
        top_field_order_cnt: 0,
        bottom_field_order_cnt: 0,
        va_reserved: [0; 4],
    };
}

#[repr(C)]
struct SequenceParameter {
    seq_parameter_set_id: u8,
    level_idc: u8,
    intra_period: u32,
    intra_idr_period: u32,
    ip_period: u32,
    bits_per_second: u32,
    max_num_ref_frames: u32,
    picture_width_in_mbs: u16,
    picture_height_in_mbs: u16,
    seq_fields: u32,
    bit_depth_luma_minus8: u8,
    bit_depth_chroma_minus8: u8,
    num_ref_frames_in_pic_order_cnt_cycle: u8,
    offset_for_non_ref_pic: i32,
    offset_for_top_to_bottom_field: i32,
    offset_for_ref_frame: [i32; 256],
    frame_cropping_flag: u8,
    frame_crop_left_offset: u32,
    frame_crop_right_offset: u32,
    frame_crop_top_offset: u32,
    frame_crop_bottom_offset: u32,
    vui_parameters_present_flag: u8,
    vui_fields: u32,
    aspect_ratio_idc: u8,
    sar_width: u32,
    sar_height: u32,
    num_units_in_tick: u32,
    time_scale: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
struct PictureParameter {
    curr_pic: PictureH264,
    reference_frames: [PictureH264; 16],
    coded_buf: Id,
    pic_parameter_set_id: u8,
    seq_parameter_set_id: u8,
    last_picture: u8,
    frame_num: u16,
    pic_init_qp: u8,
    num_ref_idx_l0_active_minus1: u8,
    num_ref_idx_l1_active_minus1: u8,
    chroma_qp_index_offset: i8,
    second_chroma_qp_index_offset: i8,
    pic_fields: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
struct SliceParameter {
    macroblock_address: u32,
    num_macroblocks: u32,
    macroblock_info: Id,
    slice_type: u8,
    pic_parameter_set_id: u8,
    idr_pic_id: u16,
    pic_order_cnt_lsb: u16,
    delta_pic_order_cnt_bottom: i32,
    delta_pic_order_cnt: [i32; 2],
    direct_spatial_mv_pred_flag: u8,
    num_ref_idx_active_override_flag: u8,
    num_ref_idx_l0_active_minus1: u8,
    num_ref_idx_l1_active_minus1: u8,
    ref_pic_list0: [PictureH264; 32],
    ref_pic_list1: [PictureH264; 32],
    luma_log2_weight_denom: u8,
    chroma_log2_weight_denom: u8,
    luma_weight_l0_flag: u8,
    luma_weight_l0: [i16; 32],
    luma_offset_l0: [i16; 32],
    chroma_weight_l0_flag: u8,
    chroma_weight_l0: [[i16; 2]; 32],
    chroma_offset_l0: [[i16; 2]; 32],
    luma_weight_l1_flag: u8,
    luma_weight_l1: [i16; 32],
    luma_offset_l1: [i16; 32],
    chroma_weight_l1_flag: u8,
    chroma_weight_l1: [[i16; 2]; 32],
    chroma_offset_l1: [[i16; 2]; 32],
    cabac_init_idc: u8,
    slice_qp_delta: i8,
    disable_deblocking_filter_idc: u8,
    slice_alpha_c0_offset_div2: i8,
    slice_beta_offset_div2: i8,
    va_reserved: [u32; 4],
}

#[repr(C)]
struct PackedHeaderParameter {
    kind: u32,
    bit_length: u32,
    has_emulation_bytes: u8,
    va_reserved: [u32; 4],
}

/// `VAEncMiscParameterBuffer` with what follows its type.
#[repr(C)]
struct Misc<T> {
    kind: u32,
    data: T,
}

#[repr(C)]
struct RateControl {
    bits_per_second: u32,
    target_percentage: u32,
    window_size: u32,
    initial_qp: u32,
    min_qp: u32,
    basic_unit_size: u32,
    rc_flags: u32,
    icq_quality_factor: u32,
    max_qp: u32,
    quality_factor: u32,
    target_frame_size: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
struct FrameRate {
    framerate: u32,
    framerate_flags: u32,
    va_reserved: [u32; 4],
}

#[repr(C)]
struct Hrd {
    initial_buffer_fullness: u32,
    buffer_size: u32,
    va_reserved: [u32; 4],
}

/// What all of the structures above are made of: integers, for which
/// every bit pattern is a value, the pointers of a [`CodedSegment`] and a
/// [`SurfaceAttrib`] aside, which are not made this way.
trait Plain: Sized {
    fn zeroed() -> Self {
        // SAFETY: only implemented for structures of integers and arrays
        // of them, for which all bits zero is a value.
        unsafe { std::mem::zeroed() }
    }
}
impl Plain for ImageFormat {}
impl Plain for Image {}
impl Plain for SequenceParameter {}
impl Plain for PictureParameter {}
impl Plain for SliceParameter {}

type Callback = unsafe extern "C" fn(*mut c_void, *const c_char);

/// The functions of libva that are used, as `va.h` and `va_drm.h` declare
/// them.
struct Lib {
    get_display_drm: unsafe extern "C" fn(c_int) -> Display,
    set_error_callback:
        unsafe extern "C" fn(Display, Option<Callback>, *mut c_void) -> Option<Callback>,
    set_info_callback:
        unsafe extern "C" fn(Display, Option<Callback>, *mut c_void) -> Option<Callback>,
    initialize: unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> Status,
    terminate: unsafe extern "C" fn(Display) -> Status,
    error_str: unsafe extern "C" fn(Status) -> *const c_char,
    max_num_entrypoints: unsafe extern "C" fn(Display) -> c_int,
    query_config_entrypoints:
        unsafe extern "C" fn(Display, c_int, *mut c_int, *mut c_int) -> Status,
    get_config_attributes:
        unsafe extern "C" fn(Display, c_int, c_int, *mut ConfigAttrib, c_int) -> Status,
    create_config:
        unsafe extern "C" fn(Display, c_int, c_int, *mut ConfigAttrib, c_int, *mut Id) -> Status,
    destroy_config: unsafe extern "C" fn(Display, Id) -> Status,
    #[allow(clippy::type_complexity)]
    create_surfaces: unsafe extern "C" fn(
        Display,
        c_uint,
        c_uint,
        c_uint,
        *mut Id,
        c_uint,
        *mut SurfaceAttrib,
        c_uint,
    ) -> Status,
    destroy_surfaces: unsafe extern "C" fn(Display, *mut Id, c_int) -> Status,
    #[allow(clippy::type_complexity)]
    create_context:
        unsafe extern "C" fn(Display, Id, c_int, c_int, c_int, *mut Id, c_int, *mut Id) -> Status,
    destroy_context: unsafe extern "C" fn(Display, Id) -> Status,
    create_buffer:
        unsafe extern "C" fn(Display, Id, c_int, c_uint, c_uint, *mut c_void, *mut Id) -> Status,
    map_buffer: unsafe extern "C" fn(Display, Id, *mut *mut c_void) -> Status,
    unmap_buffer: unsafe extern "C" fn(Display, Id) -> Status,
    destroy_buffer: unsafe extern "C" fn(Display, Id) -> Status,
    begin_picture: unsafe extern "C" fn(Display, Id, Id) -> Status,
    render_picture: unsafe extern "C" fn(Display, Id, *mut Id, c_int) -> Status,
    end_picture: unsafe extern "C" fn(Display, Id) -> Status,
    sync_surface: unsafe extern "C" fn(Display, Id) -> Status,
    /// Since libva 2.9 (VA-API 1.9); older ones do without.
    sync_buffer: Option<unsafe extern "C" fn(Display, Id, u64) -> Status>,
    derive_image: unsafe extern "C" fn(Display, Id, *mut Image) -> Status,
    create_image:
        unsafe extern "C" fn(Display, *mut ImageFormat, c_int, c_int, *mut Image) -> Status,
    destroy_image: unsafe extern "C" fn(Display, Id) -> Status,
    #[allow(clippy::type_complexity)]
    put_image: unsafe extern "C" fn(
        Display,
        Id,
        Id,
        c_int,
        c_int,
        c_uint,
        c_uint,
        c_int,
        c_int,
        c_uint,
        c_uint,
    ) -> Status,
    max_num_image_formats: unsafe extern "C" fn(Display) -> c_int,
    query_image_formats: unsafe extern "C" fn(Display, *mut ImageFormat, *mut c_int) -> Status,
    /// The libraries the functions are in: kept open for good, since a
    /// driver that was loaded does not take being unloaded.
    _va: Library,
    _drm: Library,
}

/// A function of a library, by its name.
macro_rules! function {
    ($library:expr, $name:literal) => {{
        // SAFETY: the type the symbol is read as is the field's it is
        // assigned to, which is the function's declaration in libva's
        // headers; the pointer is used while the library stays open,
        // which is for as long as the program runs (`Lib` is never
        // dropped).
        let symbol = unsafe { $library.get(concat!($name, "\0").as_bytes()) };
        *symbol.map_err(|e| format!("libva has no {}: {e}", $name))?
    }};
}

impl Lib {
    fn open() -> Result<Self, String> {
        // SAFETY: loading a library runs its initialisers; libva's and
        // those of what it needs (libdrm) set nothing up that the
        // program depends on.
        let va = unsafe { Library::new("libva.so.2") }
            .map_err(|e| format!("libva is not installed: {e}"))?;
        // SAFETY: as above.
        let drm = unsafe { Library::new("libva-drm.so.2") }
            .map_err(|e| format!("libva-drm is not installed: {e}"))?;
        Ok(Self {
            get_display_drm: function!(drm, "vaGetDisplayDRM"),
            set_error_callback: function!(va, "vaSetErrorCallback"),
            set_info_callback: function!(va, "vaSetInfoCallback"),
            initialize: function!(va, "vaInitialize"),
            terminate: function!(va, "vaTerminate"),
            error_str: function!(va, "vaErrorStr"),
            max_num_entrypoints: function!(va, "vaMaxNumEntrypoints"),
            query_config_entrypoints: function!(va, "vaQueryConfigEntrypoints"),
            get_config_attributes: function!(va, "vaGetConfigAttributes"),
            create_config: function!(va, "vaCreateConfig"),
            destroy_config: function!(va, "vaDestroyConfig"),
            create_surfaces: function!(va, "vaCreateSurfaces"),
            destroy_surfaces: function!(va, "vaDestroySurfaces"),
            create_context: function!(va, "vaCreateContext"),
            destroy_context: function!(va, "vaDestroyContext"),
            create_buffer: function!(va, "vaCreateBuffer"),
            map_buffer: function!(va, "vaMapBuffer"),
            unmap_buffer: function!(va, "vaUnmapBuffer"),
            destroy_buffer: function!(va, "vaDestroyBuffer"),
            begin_picture: function!(va, "vaBeginPicture"),
            render_picture: function!(va, "vaRenderPicture"),
            end_picture: function!(va, "vaEndPicture"),
            sync_surface: function!(va, "vaSyncSurface"),
            // SAFETY: as in `function!`.
            sync_buffer: unsafe { va.get(b"vaSyncBuffer\0") }.ok().map(|s| *s),
            derive_image: function!(va, "vaDeriveImage"),
            create_image: function!(va, "vaCreateImage"),
            destroy_image: function!(va, "vaDestroyImage"),
            put_image: function!(va, "vaPutImage"),
            max_num_image_formats: function!(va, "vaMaxNumImageFormats"),
            query_image_formats: function!(va, "vaQueryImageFormats"),
            _va: va,
            _drm: drm,
        })
    }

    /// libva, opened at the first call. One that was not there is not
    /// looked for again while the program runs.
    fn get() -> Result<&'static Self, String> {
        static LIB: OnceLock<Result<Lib, String>> = OnceLock::new();
        LIB.get_or_init(Self::open).as_ref().map_err(Clone::clone)
    }

    /// `Err` with libva's words for a status that is not success.
    fn check(&self, status: Status, what: &str) -> Result<(), String> {
        if status == STATUS_SUCCESS {
            return Ok(());
        }
        // SAFETY: takes any number and returns a string that lives as
        // long as the library, or null.
        let text = unsafe { (self.error_str)(status) };
        let text = if text.is_null() {
            "unknown error".into()
        } else {
            // SAFETY: not null, and a C string of the library's own.
            unsafe { CStr::from_ptr(text) }.to_string_lossy()
        };
        Err(format!("{what}: {text} ({status:#x})"))
    }
}

/// What libva and its drivers have to say goes to the log, not to the
/// terminal.
unsafe extern "C" fn said(_context: *mut c_void, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: libva calls this with a C string that lives for the call.
    let message = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    log::debug!("libva: {}", message.trim_end());
}

/// A picture that was encoded and is what the next one is predicted from.
#[derive(Clone, Copy)]
struct Reference {
    /// Which of the two surfaces it is in.
    slot: usize,
    frame_num: u32,
    order: i32,
}

/// One picture's work for the driver.
struct Job {
    /// `Some(idr_pic_id)` for a keyframe.
    idr: Option<u16>,
    frame_num: u32,
    order: i32,
    /// The surface the driver reconstructs the picture into.
    into: Id,
    reference: Option<(Id, Reference)>,
    /// Whether the rates are said (again).
    rates: bool,
}

/// How a surface is filled.
enum Upload {
    /// Not found out yet.
    Unknown,
    /// Through the image the surface is ([`Lib::derive_image`]).
    Derived,
    /// Through an image of this encoder's own, copied into the surface.
    Put(Image),
}

/// Encodes pictures of one size on the graphics card. See [`Encode`] for
/// what comes out.
pub(crate) struct Vaapi {
    va: &'static Lib,
    display: Display,
    /// The render node; open for as long as the display is.
    _node: File,
    config: Id,
    context: Id,
    /// The surface that is filled, and the two that take turns as the
    /// picture reconstructed and the picture predicted from.
    input: Id,
    recon: [Id; 2],
    coded: Id,
    coded_size: usize,
    upload: Upload,
    /// `RC_VBR` or `RC_CBR`.
    rate_control: u32,
    /// Which headers the driver takes from here (`ENC_PACKED_HEADER_*`).
    packed: u32,
    /// Cleared when the driver has no `vaSyncBuffer`.
    sync_buffer: Cell<bool>,
    stream: Stream,
    fps: f32,
    bitrate: u32,
    /// The rates the driver was told, `None` before the first picture.
    told: Option<(f32, u32)>,
    reference: Option<Reference>,
    /// Pictures since the last keyframe.
    run: u32,
    idr_pic_id: u16,
    keyframe_due: bool,
}

// SAFETY: a VA display may be used from any thread, one call at a time
// (libva locks it; nothing of it belongs to the thread that made it), and
// `&mut self` or the one thread a `Vaapi` is on see to "one at a time".
// The pointers in it are the display's and libva's own.
unsafe impl Send for Vaapi {}

impl Vaapi {
    /// An encoder on the first graphics card that makes one. The sizes
    /// and rates are held to what the software encoder is held to.
    pub fn new(width: u32, height: u32, fps: f32, bitrate_bps: u32) -> Result<Self, String> {
        let fps = checked_size(width, height, fps)?;
        let bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        let va = Lib::get()?;
        // The card someone named, or the first that makes an encoder.
        let named = std::env::var(NODE_NAMED)
            .ok()
            .filter(|path| !path.is_empty());
        let nodes: Vec<String> = match &named {
            Some(path) => vec![path.clone()],
            None => NODES.map(|n| format!("/dev/dri/renderD{n}")).collect(),
        };
        let mut why = String::from("no graphics card to encode on (/dev/dri/renderD*)");
        for path in nodes {
            let node = match File::options().read(true).write(true).open(&path) {
                Ok(node) => node,
                Err(e) => {
                    // Of the usual nodes one that is not there is no
                    // news; one that is and cannot be opened is.
                    if named.is_some() || e.kind() != std::io::ErrorKind::NotFound {
                        why = format!("{path}: {e}");
                    }
                    continue;
                }
            };
            match Self::on(va, node, Stream { width, height }, fps, bitrate) {
                Ok(encoder) => {
                    log::debug!("encoding on {path}");
                    return Ok(encoder);
                }
                Err(e) => why = format!("{path}: {e}"),
            }
        }
        Err(why)
    }

    fn on(
        va: &'static Lib,
        node: File,
        stream: Stream,
        fps: f32,
        bitrate: u32,
    ) -> Result<Self, String> {
        // SAFETY: takes a file descriptor, which is open and stays so
        // for as long as the display (`_node` is dropped after `drop`
        // ended the display). Returns null when it cannot.
        let display = unsafe { (va.get_display_drm)(node.as_raw_fd()) };
        if display.is_null() {
            return Err("no VA display".into());
        }
        // From here on dropping `this` lets go of what was made.
        let mut this = Self {
            va,
            display,
            _node: node,
            config: INVALID_ID,
            context: INVALID_ID,
            input: INVALID_ID,
            recon: [INVALID_ID; 2],
            coded: INVALID_ID,
            coded_size: 0,
            upload: Upload::Unknown,
            rate_control: 0,
            packed: 0,
            sync_buffer: Cell::new(va.sync_buffer.is_some()),
            stream,
            fps,
            bitrate,
            told: None,
            reference: None,
            run: 0,
            idr_pic_id: 0,
            keyframe_due: true,
        };
        // SAFETY: the display is valid; the callback is a function of
        // this program that lives as long as it, and takes no context.
        unsafe {
            (va.set_error_callback)(display, Some(said), std::ptr::null_mut());
            (va.set_info_callback)(display, Some(said), std::ptr::null_mut());
        }
        let (mut major, mut minor) = (0, 0);
        // SAFETY: a valid display and two places for the version. This
        // loads the driver of the card.
        let status = unsafe { (va.initialize)(display, &mut major, &mut minor) };
        va.check(status, "cannot start VA-API")?;

        // Which way in: the low-power one where there is one (Intel's
        // newer cards have no other), with a rate control that holds a
        // bit rate.
        // SAFETY: a display that was initialised.
        let most = unsafe { (va.max_num_entrypoints)(display) }.clamp(1, 64);
        let mut entrypoints = vec![0 as c_int; most as usize];
        let mut count: c_int = 0;
        // SAFETY: the list has room for as many as the driver said it
        // has at most, which is what the call asks for.
        let status = unsafe {
            (va.query_config_entrypoints)(
                display,
                PROFILE_H264_CONSTRAINED_BASELINE,
                entrypoints.as_mut_ptr(),
                &mut count,
            )
        };
        va.check(status, "no H.264 constrained baseline on this card")?;
        entrypoints.truncate(count.clamp(0, most) as usize);
        let mut found = None;
        let mut why = String::from("the card decodes H.264 but does not encode it");
        for entrypoint in [ENTRYPOINT_ENC_SLICE_LP, ENTRYPOINT_ENC_SLICE] {
            if !entrypoints.contains(&entrypoint) {
                continue;
            }
            let mut attribs = [
                ATTRIB_RT_FORMAT,
                ATTRIB_RATE_CONTROL,
                ATTRIB_ENC_PACKED_HEADERS,
            ]
            .map(|kind| ConfigAttrib { kind, value: 0 });
            // SAFETY: a list of three attributes and its length; the
            // driver writes their values.
            let status = unsafe {
                (va.get_config_attributes)(
                    display,
                    PROFILE_H264_CONSTRAINED_BASELINE,
                    entrypoint,
                    attribs.as_mut_ptr(),
                    attribs.len() as c_int,
                )
            };
            if let Err(e) = va.check(status, "cannot ask what the encoder does") {
                why = e;
                continue;
            }
            let [format, rates, packed] = attribs.map(|a| a.value);
            if format == ATTRIB_NOT_SUPPORTED || format & RT_FORMAT_YUV420 == 0 {
                why = "the encoder takes no 4:2:0 pictures".into();
                continue;
            }
            // A rate that may go below what was asked rather than one
            // held by padding: a screen that stands still costs nothing.
            let rate_control = match rates {
                ATTRIB_NOT_SUPPORTED => 0,
                rates if rates & RC_VBR != 0 => RC_VBR,
                rates if rates & RC_CBR != 0 => RC_CBR,
                _ => 0,
            };
            if rate_control == 0 {
                why = "the encoder holds no bit rate".into();
                continue;
            }
            let packed = match packed {
                ATTRIB_NOT_SUPPORTED => 0,
                packed => packed & (ENC_PACKED_HEADER_SEQUENCE | ENC_PACKED_HEADER_SLICE),
            };
            found = Some((entrypoint, rate_control, packed));
            break;
        }
        let Some((entrypoint, rate_control, packed)) = found else {
            return Err(why);
        };
        this.rate_control = rate_control;
        this.packed = packed;

        let mut attribs = vec![
            ConfigAttrib {
                kind: ATTRIB_RT_FORMAT,
                value: RT_FORMAT_YUV420,
            },
            ConfigAttrib {
                kind: ATTRIB_RATE_CONTROL,
                value: rate_control,
            },
        ];
        if packed != 0 {
            attribs.push(ConfigAttrib {
                kind: ATTRIB_ENC_PACKED_HEADERS,
                value: packed,
            });
        }
        // SAFETY: the list and its length, and a place for the id.
        let status = unsafe {
            (va.create_config)(
                display,
                PROFILE_H264_CONSTRAINED_BASELINE,
                entrypoint,
                attribs.as_mut_ptr(),
                attribs.len() as c_int,
                &mut this.config,
            )
        };
        va.check(status, "cannot set the encoder up")?;

        // The surfaces are whole macroblocks; the picture is their top
        // left, and the stream says where it ends.
        let (across, down) = stream.macroblocks();
        let (wide, high) = (across * 16, down * 16);
        let mut nv12 = SurfaceAttrib {
            kind: SURFACE_ATTRIB_PIXEL_FORMAT,
            flags: SURFACE_ATTRIB_SETTABLE,
            value: GenericValue {
                kind: GENERIC_VALUE_INTEGER,
                value: GenericUnion {
                    i: FOURCC_NV12 as i32,
                },
            },
        };
        let mut surfaces = [INVALID_ID; 3];
        // SAFETY: room for three ids, and one attribute.
        let status = unsafe {
            (va.create_surfaces)(
                display,
                RT_FORMAT_YUV420,
                wide,
                high,
                surfaces.as_mut_ptr(),
                surfaces.len() as c_uint,
                &mut nv12,
                1,
            )
        };
        va.check(status, "no surfaces of this size")?;
        [this.input, this.recon[0], this.recon[1]] = surfaces;
        // SAFETY: the config made above, the three surfaces as the
        // context's render targets, and a place for the id.
        let status = unsafe {
            (va.create_context)(
                display,
                this.config,
                wide as c_int,
                high as c_int,
                PROGRESSIVE,
                surfaces.as_mut_ptr(),
                surfaces.len() as c_int,
                &mut this.context,
            )
        };
        va.check(status, "no encoder for this size")?;

        // Room for the largest picture the driver could make of this
        // size (what FFmpeg gives it); what is taken from it is another
        // matter, see `collect`.
        let coded_size = 3 * wide as usize * high as usize + (1 << 16);
        // SAFETY: a buffer of the driver's own, of `coded_size` bytes,
        // with nothing to copy into it.
        let status = unsafe {
            (va.create_buffer)(
                display,
                this.context,
                BUFFER_CODED,
                coded_size as c_uint,
                1,
                std::ptr::null_mut(),
                &mut this.coded,
            )
        };
        va.check(status, "no room for encoded pictures")?;
        this.coded_size = coded_size;
        Ok(this)
    }

    /// The size of the surfaces: whole macroblocks.
    fn surface_size(&self) -> (usize, usize) {
        let (across, down) = self.stream.macroblocks();
        (across as usize * 16, down as usize * 16)
    }

    fn check(&self, status: Status, what: &str) -> Result<(), String> {
        self.va.check(status, what)
    }

    /// Fills the input surface with `frame`.
    fn fill(&mut self, frame: &I420) -> Result<(), String> {
        let (va, display) = (self.va, self.display);
        if !matches!(self.upload, Upload::Put(_)) {
            let mut image = Image::zeroed();
            // SAFETY: a surface of this display and a place for the
            // image's description.
            let status = unsafe { (va.derive_image)(display, self.input, &mut image) };
            if status == STATUS_SUCCESS {
                let nv12 = image.format.fourcc == FOURCC_NV12;
                let written = if nv12 {
                    self.write(&image, frame)
                } else {
                    Ok(())
                };
                // SAFETY: the image derived above, destroyed once.
                let status = unsafe { (va.destroy_image)(display, image.image_id) };
                let destroyed = self.check(status, "cannot let go of the surface's image");
                if nv12 {
                    self.upload = Upload::Derived;
                    return written.and(destroyed);
                }
            }
            if matches!(self.upload, Upload::Derived) {
                // It was the surface's image before, and is not now.
                return Err("cannot reach the surface any more".into());
            }
            // This driver does not hand out its surfaces (Mesa's, for
            // some): an image of our own, copied in.
            self.upload = Upload::Put(self.own_image()?);
        }
        let Upload::Put(image) = &self.upload else {
            return Err("no way to fill a surface".into());
        };
        let image = *image;
        self.write(&image, frame)?;
        let (wide, high) = self.surface_size();
        // SAFETY: an image and a surface of this display, both of
        // `wide`×`high`, copied whole.
        let status = unsafe {
            (va.put_image)(
                display,
                self.input,
                image.image_id,
                0,
                0,
                wide as c_uint,
                high as c_uint,
                0,
                0,
                wide as c_uint,
                high as c_uint,
            )
        };
        self.check(status, "cannot copy the picture to the card")
    }

    /// An NV12 image of the surfaces' size.
    fn own_image(&self) -> Result<Image, String> {
        let (va, display) = (self.va, self.display);
        // SAFETY: a display that was initialised.
        let most = unsafe { (va.max_num_image_formats)(display) }.clamp(1, 256);
        let mut formats = vec![ImageFormat::zeroed(); most as usize];
        let mut count: c_int = 0;
        // SAFETY: room for as many formats as the driver has at most.
        let status = unsafe { (va.query_image_formats)(display, formats.as_mut_ptr(), &mut count) };
        self.check(status, "cannot ask for the image formats")?;
        formats.truncate(count.clamp(0, most) as usize);
        let mut format = formats
            .into_iter()
            .find(|f| f.fourcc == FOURCC_NV12)
            .ok_or("the card takes no NV12 images")?;
        let (wide, high) = self.surface_size();
        let mut image = Image::zeroed();
        // SAFETY: a format the driver listed, and a place for the
        // image's description.
        let status = unsafe {
            (va.create_image)(
                display,
                &mut format,
                wide as c_int,
                high as c_int,
                &mut image,
            )
        };
        self.check(status, "no image to fill a surface through")?;
        Ok(image)
    }

    /// Writes `frame` into an NV12 image as large as the surfaces, its
    /// last row and column going on to their edge.
    fn write(&self, image: &Image, frame: &I420) -> Result<(), String> {
        let (va, display) = (self.va, self.display);
        let (wide, high) = self.surface_size();
        let layout = Layout::of(image, wide, high)?;
        let mut mapped: *mut c_void = std::ptr::null_mut();
        // SAFETY: the image's buffer, and a place for where it is.
        let status = unsafe { (va.map_buffer)(display, image.buf, &mut mapped) };
        self.check(status, "cannot reach the image")?;
        let written = if mapped.is_null() {
            Err("the image is nowhere".to_string())
        } else {
            // SAFETY: the driver mapped the image's buffer, which by
            // its own description is `data_size` bytes, at `mapped`; it
            // stays there until it is unmapped below, and nothing else
            // has it meanwhile.
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(mapped.cast::<u8>(), image.data_size as usize)
            };
            layout.write(bytes, frame)
        };
        // SAFETY: the buffer mapped above.
        let status = unsafe { (va.unmap_buffer)(display, image.buf) };
        written.and(self.check(status, "cannot hand the image back"))
    }

    /// A buffer of the context with a copy of `data`.
    fn buffer<T>(&self, into: &mut Buffers<'_>, kind: c_int, data: &mut T) -> Result<(), String> {
        self.buffer_of(into, kind, (data as *mut T).cast(), size_of::<T>())
    }

    fn buffer_of(
        &self,
        into: &mut Buffers<'_>,
        kind: c_int,
        data: *mut c_void,
        len: usize,
    ) -> Result<(), String> {
        let mut id = INVALID_ID;
        // SAFETY: `data` points at `len` bytes that live for the call,
        // of which the driver takes a copy.
        let status = unsafe {
            (self.va.create_buffer)(
                self.display,
                self.context,
                kind,
                len as c_uint,
                1,
                data,
                &mut id,
            )
        };
        self.check(status, "the card takes no parameters")?;
        into.ids.push(id);
        Ok(())
    }

    /// A header written here, for the driver to put into the stream.
    fn packed(
        &self,
        into: &mut Buffers<'_>,
        kind: u32,
        bytes: &mut [u8],
        bits: usize,
    ) -> Result<(), String> {
        let mut parameter = PackedHeaderParameter {
            kind,
            bit_length: bits as u32,
            // What could be read as a start code is escaped already.
            has_emulation_bytes: 1,
            va_reserved: [0; 4],
        };
        self.buffer(into, BUFFER_PACKED_HEADER, &mut parameter)?;
        let len = bits.div_ceil(8).min(bytes.len());
        self.buffer_of(
            into,
            BUFFER_PACKED_HEADER_DATA,
            bytes.as_mut_ptr().cast(),
            len,
        )
    }

    /// Has the picture in the input surface encoded, and returns what
    /// the driver made of it.
    fn submit(&self, job: &Job) -> Result<Vec<u8>, String> {
        let (va, display) = (self.va, self.display);
        let (across, down) = self.stream.macroblocks();
        let mut buffers = Buffers {
            owner: self,
            ids: Vec::with_capacity(12),
        };
        // The order is FFmpeg's: sequence, rates, picture, the packed
        // parameter sets, then the slice with its header in front.
        if job.idr.is_some() {
            self.buffer(&mut buffers, BUFFER_SEQUENCE, &mut self.sequence())?;
        }
        if job.rates {
            let bitrate = self.bitrate;
            let mut rates = Misc {
                kind: MISC_RATE_CONTROL,
                data: RateControl {
                    bits_per_second: bitrate,
                    // All of it may be used, none of it has to be.
                    target_percentage: 100,
                    // Milliseconds the rate is held over.
                    window_size: 1000,
                    initial_qp: 0,
                    min_qp: 0,
                    basic_unit_size: 0,
                    rc_flags: if self.rate_control == RC_CBR {
                        RC_FLAG_NO_STUFFING
                    } else {
                        0
                    },
                    icq_quality_factor: 0,
                    max_qp: 0,
                    quality_factor: 0,
                    target_frame_size: 0,
                    va_reserved: [0; 4],
                },
            };
            self.buffer(&mut buffers, BUFFER_MISC, &mut rates)?;
            // The model of a receiver's buffer: a second's worth, three
            // quarters full at the start (FFmpeg's).
            let mut hrd = Misc {
                kind: MISC_HRD,
                data: Hrd {
                    initial_buffer_fullness: bitrate / 4 * 3,
                    buffer_size: bitrate,
                    va_reserved: [0; 4],
                },
            };
            self.buffer(&mut buffers, BUFFER_MISC, &mut hrd)?;
            // Hundredths of a picture a second over a hundred: the low
            // half is the numerator, the high one the denominator.
            let hundredths = (self.fps * 100.0).round().clamp(100.0, 6000.0) as u32;
            let mut rate = Misc {
                kind: MISC_FRAME_RATE,
                data: FrameRate {
                    framerate: hundredths | 100 << 16,
                    framerate_flags: 0,
                    va_reserved: [0; 4],
                },
            };
            self.buffer(&mut buffers, BUFFER_MISC, &mut rate)?;
        }

        let current = PictureH264 {
            picture_id: job.into,
            frame_idx: job.frame_num,
            flags: 0,
            top_field_order_cnt: job.order,
            bottom_field_order_cnt: job.order,
            va_reserved: [0; 4],
        };
        let reference = job.reference.map(|(surface, reference)| PictureH264 {
            picture_id: surface,
            frame_idx: reference.frame_num,
            flags: PICTURE_SHORT_TERM_REFERENCE,
            top_field_order_cnt: reference.order,
            bottom_field_order_cnt: reference.order,
            va_reserved: [0; 4],
        });
        let mut picture = PictureParameter::zeroed();
        picture.curr_pic = current;
        picture.reference_frames = [PictureH264::NONE; 16];
        if let Some(reference) = reference {
            picture.reference_frames[0] = reference;
        }
        picture.coded_buf = self.coded;
        picture.frame_num = job.frame_num as u16;
        picture.pic_init_qp = headers::PIC_INIT_QP;
        picture.pic_fields = PIC_REFERENCE | if job.idr.is_some() { PIC_IDR } else { 0 };
        self.buffer(&mut buffers, BUFFER_PICTURE, &mut picture)?;

        if job.idr.is_some() && self.packed & ENC_PACKED_HEADER_SEQUENCE != 0 {
            // Both parameter sets as the one header of the sequence.
            let mut sets = [self.stream.sps(), self.stream.pps()].concat();
            let bits = sets.len() * 8;
            self.packed(&mut buffers, PACKED_HEADER_SEQUENCE, &mut sets, bits)?;
        }
        if self.packed & ENC_PACKED_HEADER_SLICE != 0 {
            let (mut header, bits) = headers::slice_header(job.frame_num, job.idr)?;
            self.packed(&mut buffers, PACKED_HEADER_SLICE, &mut header, bits)?;
        }
        let mut slice = SliceParameter::zeroed();
        slice.num_macroblocks = across * down;
        slice.macroblock_info = INVALID_ID;
        // I (2) or P (0).
        slice.slice_type = if job.idr.is_some() { 2 } else { 0 };
        slice.idr_pic_id = job.idr.unwrap_or(self.idr_pic_id);
        slice.ref_pic_list0 = [PictureH264::NONE; 32];
        slice.ref_pic_list1 = [PictureH264::NONE; 32];
        if let Some(reference) = reference {
            slice.ref_pic_list0[0] = reference;
        }
        self.buffer(&mut buffers, BUFFER_SLICE, &mut slice)?;

        // SAFETY: the context and the surface that was filled.
        let status = unsafe { (va.begin_picture)(display, self.context, self.input) };
        self.check(status, "the card does not begin the picture")?;
        // SAFETY: the buffers made above, and how many.
        let status = unsafe {
            (va.render_picture)(
                display,
                self.context,
                buffers.ids.as_mut_ptr(),
                buffers.ids.len() as c_int,
            )
        };
        let rendered = self.check(status, "the card does not take the picture");
        // A picture that was begun is ended, whatever came between.
        // SAFETY: the context a picture was begun in.
        let status = unsafe { (va.end_picture)(display, self.context) };
        rendered.and(self.check(status, "the card does not encode the picture"))?;
        drop(buffers);

        self.wait()?;
        let mut first: *mut c_void = std::ptr::null_mut();
        // SAFETY: the buffer of encoded pictures, and a place for the
        // first of its segments.
        let status = unsafe { (va.map_buffer)(display, self.coded, &mut first) };
        self.check(status, "cannot reach the encoded picture")?;
        let collected = self.collect(first.cast());
        // SAFETY: the buffer mapped above; nothing of it is held on to.
        let status = unsafe { (va.unmap_buffer)(display, self.coded) };
        let raw = collected?;
        self.check(status, "cannot hand the encoded picture back")?;
        Ok(raw)
    }

    /// Waits until the picture is encoded, and not for ever where the
    /// driver lets one say so.
    fn wait(&self) -> Result<(), String> {
        let (va, display) = (self.va, self.display);
        if let Some(sync_buffer) = va.sync_buffer.filter(|_| self.sync_buffer.get()) {
            // SAFETY: the buffer the picture is encoded into.
            let status = unsafe { sync_buffer(display, self.coded, PATIENCE_NS) };
            match status {
                STATUS_ERROR_UNIMPLEMENTED => self.sync_buffer.set(false),
                STATUS_ERROR_TIMEDOUT => {
                    return Err("the card did not encode the picture in time".into());
                }
                status => return self.check(status, "the card did not encode the picture"),
            }
        }
        // SAFETY: the surface the picture was begun on.
        let status = unsafe { (va.sync_surface)(display, self.input) };
        self.check(status, "the card did not encode the picture")
    }

    /// The bytes of the encoded picture, from the list the driver mapped.
    fn collect(&self, first: *const CodedSegment) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut at = first;
        for _ in 0..MAX_SEGMENTS {
            if at.is_null() {
                return Ok(out);
            }
            // SAFETY: `at` is the first segment the driver mapped or
            // the `next` of one, which by `va.h` is a segment or null;
            // they live until the buffer is unmapped, which is after
            // this returns. Read without trusting its alignment.
            let segment = unsafe { at.read_unaligned() };
            if segment.status & CODED_SLICE_OVERFLOW != 0 {
                return Err("the encoded picture did not fit its buffer".into());
            }
            if segment.status & CODED_BAD_BITSTREAM != 0 {
                return Err("the card says the encoded picture is damaged".into());
            }
            if segment.bit_offset != 0 {
                return Err("the encoded picture starts between bytes".into());
            }
            let size = segment.size as usize;
            // A size no buffer of ours has is a size made up.
            if size > self.coded_size || out.len() + size > MAX_FRAME_BYTES {
                return Err(format!(
                    "the encoded picture is too large ({} bytes and more)",
                    out.len().saturating_add(size)
                ));
            }
            if size > 0 {
                if segment.buf.is_null() {
                    return Err("a part of the encoded picture is nowhere".into());
                }
                // SAFETY: by `va.h` `buf` points at `size` bytes of the
                // mapped buffer, and `size` is no more than the buffer
                // has. That the driver tells the truth about where its
                // own memory is has to be taken on trust.
                let bytes = unsafe { std::slice::from_raw_parts(segment.buf.cast::<u8>(), size) };
                out.extend_from_slice(bytes);
            }
            at = segment.next.cast();
        }
        Err("the encoded picture has no end".into())
    }

    /// What the driver is told of the stream: the parameter set of
    /// [`Stream::sps`] again, for a driver that writes its own.
    fn sequence(&self) -> SequenceParameter {
        let (across, down) = self.stream.macroblocks();
        let (crop_right, crop_bottom) = self.stream.crop();
        let mut s = SequenceParameter::zeroed();
        s.level_idc = self.stream.level();
        s.intra_period = KEYFRAME_DISTANCE;
        s.intra_idr_period = KEYFRAME_DISTANCE;
        s.ip_period = 1;
        s.bits_per_second = self.bitrate;
        s.max_num_ref_frames = 1;
        s.picture_width_in_mbs = across as u16;
        s.picture_height_in_mbs = down as u16;
        s.seq_fields = SEQ_CHROMA_420
            | SEQ_FRAME_MBS_ONLY
            | SEQ_DIRECT_8X8_INFERENCE
            | headers::LOG2_MAX_FRAME_NUM_MINUS4 << SEQ_LOG2_MAX_FRAME_NUM_MINUS4
            | headers::PIC_ORDER_CNT_TYPE << SEQ_PIC_ORDER_CNT_TYPE;
        s.frame_cropping_flag = u8::from(crop_right > 0 || crop_bottom > 0);
        s.frame_crop_right_offset = crop_right;
        s.frame_crop_bottom_offset = crop_bottom;
        s.vui_parameters_present_flag = 1;
        s.vui_fields = VUI_BITSTREAM_RESTRICTION
            | headers::LOG2_MAX_MV_LENGTH << VUI_LOG2_MAX_MV_LENGTH_HORIZONTAL
            | headers::LOG2_MAX_MV_LENGTH << VUI_LOG2_MAX_MV_LENGTH_VERTICAL
            | VUI_MOTION_VECTORS_OVER_PIC_BOUNDARIES;
        s
    }

    fn encode_checked(&mut self, frame: &I420, keyframe: bool) -> Result<Vec<u8>, String> {
        let (w, h) = (self.stream.width, self.stream.height);
        if (frame.width, frame.height) != (w, h) {
            return Err(format!(
                "picture is {}x{}, the encoder takes {w}x{h}",
                frame.width, frame.height
            ));
        }
        if frame.data.len() != w as usize * h as usize * 3 / 2 {
            return Err("the picture's bytes do not match its size".into());
        }
        self.keyframe_due |= keyframe || self.reference.is_none() || self.run >= MAX_RUN;
        let key = self.keyframe_due;
        self.fill(frame)?;

        let slot = self.reference.map_or(0, |r| 1 - r.slot);
        let run = if key { 0 } else { self.run };
        let now = Reference {
            slot,
            frame_num: run % headers::MAX_FRAME_NUM,
            order: (run * 2) as i32,
        };
        let rates = Some((self.fps, self.bitrate));
        if key {
            // Another number for every keyframe tried, so that no two in
            // a row have the same, whichever of them come out.
            self.idr_pic_id = self.idr_pic_id.wrapping_add(1);
        }
        let job = Job {
            idr: key.then_some(self.idr_pic_id),
            frame_num: now.frame_num,
            order: now.order,
            into: self.recon[slot],
            reference: self
                .reference
                .filter(|_| !key)
                .map(|r| (self.recon[r.slot], r)),
            rates: key || self.told != rates,
        };
        let raw = self.submit(&job)?;
        self.told = rates;
        let out = checked(&raw, key, &self.stream)?;
        if out.is_empty() {
            // The driver left the picture out. What it made of its
            // surfaces meanwhile is not known: the next is a keyframe.
            self.keyframe_due = true;
            return Ok(out);
        }
        if key {
            self.keyframe_due = false;
        }
        self.reference = Some(now);
        self.run = run + 1;
        Ok(out)
    }
}

impl Drop for Vaapi {
    fn drop(&mut self) {
        let (va, display) = (self.va, self.display);
        // SAFETY: each id is one this display made and is destroyed
        // once, what uses another before it; the display itself last.
        // `vaTerminate` is also how a display that never started is let
        // go of. Nothing can be done about what fails here.
        unsafe {
            if let Upload::Put(image) = &self.upload {
                (va.destroy_image)(display, image.image_id);
            }
            if self.coded != INVALID_ID {
                (va.destroy_buffer)(display, self.coded);
            }
            if self.context != INVALID_ID {
                (va.destroy_context)(display, self.context);
            }
            let mut surfaces = [self.input, self.recon[0], self.recon[1]];
            if self.input != INVALID_ID {
                (va.destroy_surfaces)(display, surfaces.as_mut_ptr(), surfaces.len() as c_int);
            }
            if self.config != INVALID_ID {
                (va.destroy_config)(display, self.config);
            }
            (va.terminate)(display);
        }
    }
}

/// The parameter buffers of one picture, destroyed when it was handed in
/// or could not be.
struct Buffers<'a> {
    owner: &'a Vaapi,
    ids: Vec<Id>,
}

impl Drop for Buffers<'_> {
    fn drop(&mut self) {
        for &id in &self.ids {
            // SAFETY: a buffer this display made, destroyed once. Since
            // VA-API 1.0 they are the caller's to destroy also after
            // they were rendered.
            unsafe { (self.owner.va.destroy_buffer)(self.owner.display, id) };
        }
    }
}

impl Encode for Vaapi {
    fn size(&self) -> (u32, u32) {
        (self.stream.width, self.stream.height)
    }

    fn bitrate(&self) -> u32 {
        self.bitrate
    }

    fn fps(&self) -> f32 {
        self.fps
    }

    /// Taken with the next picture: the driver starts its rate control
    /// again from there, without a keyframe.
    fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
        self.bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        Ok(())
    }

    fn set_fps(&mut self, fps: f32) -> Result<(), String> {
        if !fps.is_finite() {
            return Err("frame rate is not a number".into());
        }
        self.fps = fps.clamp(1.0, 60.0);
        Ok(())
    }

    fn encode_i420(&mut self, frame: &I420, keyframe: bool) -> Result<Vec<u8>, String> {
        let result = self.encode_checked(frame, keyframe);
        if result.is_err() {
            // Whatever state the driver is in: from a keyframe, if at all.
            self.reference = None;
        }
        result
    }

    fn hardware(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "VA-API"
    }
}

/// Where the planes of an NV12 image are, once its description was held
/// against its size.
#[derive(Debug)]
struct Layout {
    wide: usize,
    high: usize,
    luma: (usize, usize),
    chroma: (usize, usize),
}

impl Layout {
    /// `Err` for an image that is not NV12 of at least `wide`×`high`
    /// (both multiples of 16), or whose planes are not inside its bytes.
    fn of(image: &Image, wide: usize, high: usize) -> Result<Self, String> {
        let bad = || "the card describes an image that cannot be".to_string();
        if image.format.fourcc != FOURCC_NV12 || image.num_planes < 2 {
            return Err("the card's image is not NV12".into());
        }
        if (image.width as usize) < wide || (image.height as usize) < high {
            return Err(bad());
        }
        let size = image.data_size as usize;
        let plane = |n: usize, rows: usize| {
            let (offset, pitch) = (image.offsets[n] as usize, image.pitches[n] as usize);
            // The last byte written: the end of the last row.
            let end = pitch
                .checked_mul(rows.saturating_sub(1))
                .and_then(|n| n.checked_add(offset))
                .and_then(|n| n.checked_add(wide));
            match end {
                Some(end) if pitch >= wide && end <= size => Ok((offset, pitch)),
                _ => Err(bad()),
            }
        };
        Ok(Self {
            wide,
            high,
            luma: plane(0, high)?,
            chroma: plane(1, high / 2)?,
        })
    }

    /// `frame` as NV12 into `bytes`: its Y plane, then U and V taking
    /// turns, each row and column that is past the picture a copy of its
    /// last.
    fn write(&self, bytes: &mut [u8], frame: &I420) -> Result<(), String> {
        let short = || "the image is smaller than it says".to_string();
        let (w, h) = (frame.width as usize, frame.height as usize);
        if w == 0 || h == 0 || w > self.wide || h > self.high || frame.data.len() != w * h * 3 / 2 {
            return Err("the picture does not fit the image".into());
        }
        let (y, u, v) = frame.planes();
        let (offset, pitch) = self.luma;
        for row in 0..self.high {
            let from = &y[row.min(h - 1) * w..][..w];
            let at = offset + row * pitch;
            let to = bytes.get_mut(at..at + self.wide).ok_or_else(short)?;
            to[..w].copy_from_slice(from);
            to[w..].fill(from[w - 1]);
        }
        let (cw, ch) = (w / 2, h / 2);
        let (offset, pitch) = self.chroma;
        for row in 0..self.high / 2 {
            let from = row.min(ch - 1) * cw;
            let (u, v) = (&u[from..][..cw], &v[from..][..cw]);
            let at = offset + row * pitch;
            let to = bytes.get_mut(at..at + self.wide).ok_or_else(short)?;
            let (pairs, _) = to.as_chunks_mut::<2>();
            for (x, pair) in pairs.iter_mut().enumerate() {
                let x = x.min(cw - 1);
                *pair = [u[x], v[x]];
            }
        }
        Ok(())
    }
}

/// What a driver made of a picture, as the stream this crate sends: only
/// slices and parameter sets (whatever else the driver put in, such as
/// filler to hold a rate, is left out), the parameter sets in front of a
/// keyframe, a keyframe exactly when one was asked for, no more than
/// [`MAX_FRAME_BYTES`]. Empty for a picture the driver left out.
///
/// `Err` for anything else, and for a parameter set that is not the one
/// written here and does not say the same where it matters: constrained
/// baseline, the size, and the colours.
fn checked(raw: &[u8], keyframe: bool, stream: &Stream) -> Result<Vec<u8>, String> {
    if raw.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "the encoded picture is too large ({} bytes)",
            raw.len()
        ));
    }
    let mut out = Vec::with_capacity(raw.len() + 16);
    let (mut sps, mut pps, mut key, mut other) = (false, false, false, false);
    for unit in nal::units(raw) {
        let header = unit.first().copied().unwrap_or(0x80);
        if header & 0x80 != 0 {
            return Err("the card made a damaged NAL unit".into());
        }
        match header & 0x1f {
            NAL_SPS => {
                same_stream(unit, stream)?;
                sps = true;
            }
            NAL_PPS => pps = true,
            NAL_IDR => {
                if !(sps && pps) {
                    return Err("the card made a keyframe without its parameter sets".into());
                }
                key = true;
            }
            NAL_SLICE => other = true,
            NAL_PARTITION_A..=NAL_PARTITION_C => {
                return Err("the card made data partitions".into());
            }
            _ => continue,
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(unit);
    }
    if !key && !other {
        return Ok(Vec::new());
    }
    if key && other {
        return Err("the card mixed a keyframe with other slices".into());
    }
    if key != keyframe {
        return Err(if keyframe {
            "the card made no keyframe when asked for one".into()
        } else {
            "the card made a keyframe that was not asked for".into()
        });
    }
    if out.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "the encoded picture is too large ({} bytes)",
            out.len()
        ));
    }
    Ok(out)
}

/// Whether a sequence parameter set a driver wrote is the one written
/// here, or says the same of profile, size and colours.
fn same_stream(unit: &[u8], stream: &Stream) -> Result<(), String> {
    if stream.sps().get(4..) == Some(unit) {
        return Ok(());
    }
    let (across, down) = stream.macroblocks();
    let baseline = unit.get(1) == Some(&66) && unit.get(2).is_some_and(|flags| flags & 0x40 != 0);
    let size = nal::sps_size(unit).ok() == Some((across * 16, down * 16));
    let colour = nal::sps_colour(unit)
        == Colour {
            full_range: false,
            bt709: false,
        };
    if baseline && size && colour {
        return Ok(());
    }
    Err(format!(
        "the card writes its own parameter set, which is not ours (constrained baseline: \
         {baseline}, size: {size}, colours: {colour})"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    /// The structures against `va/va.h` and `va/va_enc_h264.h` of libva
    /// 2.20 on x86-64: `sizeof`, and `offsetof` wherever padding could
    /// have moved a field. (The numbers are a C compiler's.)
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn the_structures_are_libvas() {
        assert_eq!(size_of::<ConfigAttrib>(), 8);
        assert_eq!(size_of::<GenericValue>(), 16);
        assert_eq!(offset_of!(GenericValue, value), 8);
        assert_eq!(size_of::<SurfaceAttrib>(), 24);
        assert_eq!(offset_of!(SurfaceAttrib, value), 8);
        assert_eq!(size_of::<PackedHeaderParameter>(), 28);
        assert_eq!(size_of::<Misc<RateControl>>(), 4 + 60);
        assert_eq!(offset_of!(RateControl, rc_flags), 24);
        assert_eq!(offset_of!(RateControl, max_qp), 32);
        assert_eq!(size_of::<Misc<FrameRate>>(), 4 + 24);
        assert_eq!(size_of::<Misc<Hrd>>(), 4 + 24);
        assert_eq!(offset_of!(Misc<Hrd>, data), 4);
        assert_eq!(size_of::<CodedSegment>(), 48);
        assert_eq!(offset_of!(CodedSegment, buf), 16);
        assert_eq!(offset_of!(CodedSegment, next), 24);
        assert_eq!(size_of::<ImageFormat>(), 48);
        assert_eq!((size_of::<Image>(), align_of::<Image>()), (120, 4));
        assert_eq!(offset_of!(Image, buf), 52);
        assert_eq!(offset_of!(Image, width), 56);
        assert_eq!(offset_of!(Image, data_size), 60);
        assert_eq!(offset_of!(Image, pitches), 68);
        assert_eq!(offset_of!(Image, offsets), 80);
        assert_eq!(offset_of!(Image, num_palette_entries), 92);
        assert_eq!(size_of::<PictureH264>(), 36);

        assert_eq!(size_of::<SequenceParameter>(), 1132);
        assert_eq!(offset_of!(SequenceParameter, intra_period), 4);
        assert_eq!(offset_of!(SequenceParameter, picture_width_in_mbs), 24);
        assert_eq!(offset_of!(SequenceParameter, seq_fields), 28);
        assert_eq!(offset_of!(SequenceParameter, bit_depth_luma_minus8), 32);
        assert_eq!(offset_of!(SequenceParameter, offset_for_non_ref_pic), 36);
        assert_eq!(offset_of!(SequenceParameter, offset_for_ref_frame), 44);
        assert_eq!(offset_of!(SequenceParameter, frame_cropping_flag), 1068);
        assert_eq!(offset_of!(SequenceParameter, frame_crop_left_offset), 1072);
        assert_eq!(
            offset_of!(SequenceParameter, vui_parameters_present_flag),
            1088
        );
        assert_eq!(offset_of!(SequenceParameter, vui_fields), 1092);
        assert_eq!(offset_of!(SequenceParameter, aspect_ratio_idc), 1096);
        assert_eq!(offset_of!(SequenceParameter, sar_width), 1100);
        assert_eq!(offset_of!(SequenceParameter, time_scale), 1112);

        assert_eq!(size_of::<PictureParameter>(), 648);
        assert_eq!(offset_of!(PictureParameter, reference_frames), 36);
        assert_eq!(offset_of!(PictureParameter, coded_buf), 612);
        assert_eq!(offset_of!(PictureParameter, pic_parameter_set_id), 616);
        assert_eq!(offset_of!(PictureParameter, frame_num), 620);
        assert_eq!(offset_of!(PictureParameter, pic_init_qp), 622);
        assert_eq!(
            offset_of!(PictureParameter, second_chroma_qp_index_offset),
            626
        );
        assert_eq!(offset_of!(PictureParameter, pic_fields), 628);

        assert_eq!(size_of::<SliceParameter>(), 3140);
        assert_eq!(offset_of!(SliceParameter, slice_type), 12);
        assert_eq!(offset_of!(SliceParameter, idr_pic_id), 14);
        assert_eq!(offset_of!(SliceParameter, delta_pic_order_cnt_bottom), 20);
        assert_eq!(offset_of!(SliceParameter, direct_spatial_mv_pred_flag), 32);
        assert_eq!(offset_of!(SliceParameter, ref_pic_list0), 36);
        assert_eq!(offset_of!(SliceParameter, ref_pic_list1), 1188);
        assert_eq!(offset_of!(SliceParameter, luma_log2_weight_denom), 2340);
        assert_eq!(offset_of!(SliceParameter, cabac_init_idc), 3118);
        assert_eq!(offset_of!(SliceParameter, slice_qp_delta), 3119);
        assert_eq!(offset_of!(SliceParameter, slice_beta_offset_div2), 3122);
    }

    /// The bits of the fields that are unions of bit fields in C, as a C
    /// compiler sets them (`x.bits.field = 1; x.value`).
    #[test]
    fn the_bit_fields_are_libvas() {
        assert_eq!(SEQ_CHROMA_420, 0x1);
        assert_eq!(SEQ_FRAME_MBS_ONLY, 0x4);
        assert_eq!(SEQ_DIRECT_8X8_INFERENCE, 0x20);
        assert_eq!(1u32 << SEQ_LOG2_MAX_FRAME_NUM_MINUS4, 0x40);
        assert_eq!(1u32 << SEQ_PIC_ORDER_CNT_TYPE, 0x400);
        assert_eq!(VUI_BITSTREAM_RESTRICTION, 0x4);
        assert_eq!(1u32 << VUI_LOG2_MAX_MV_LENGTH_HORIZONTAL, 0x8);
        assert_eq!(1u32 << VUI_LOG2_MAX_MV_LENGTH_VERTICAL, 0x100);
        assert_eq!(VUI_MOTION_VECTORS_OVER_PIC_BOUNDARIES, 0x8000);
        assert_eq!(PIC_IDR, 0x1);
        assert_eq!(PIC_REFERENCE, 0x2);
        assert_eq!(RC_FLAG_NO_STUFFING, 0x4);
    }

    fn image(wide: u16, high: u16, pitch: u32, data_size: u32) -> Image {
        let mut image = Image::zeroed();
        image.format.fourcc = FOURCC_NV12;
        (image.width, image.height) = (wide, high);
        image.num_planes = 2;
        image.pitches = [pitch, pitch, 0];
        image.offsets = [0, pitch * u32::from(high), 0];
        image.data_size = data_size;
        image
    }

    #[test]
    fn a_picture_is_written_as_nv12_to_the_edge_of_the_surface() {
        // 6×4 in a surface of 16×16 whose rows are 20 bytes apart.
        let frame = I420 {
            width: 6,
            height: 4,
            data: (1..=24).chain(101..=106).chain(201..=206).collect(),
        };
        let image = image(16, 16, 20, 20 * 24);
        let layout = Layout::of(&image, 16, 16).unwrap();
        let mut bytes = vec![0xeeu8; 20 * 24];
        layout.write(&mut bytes, &frame).unwrap();
        let row = |n: usize| &bytes[n * 20..n * 20 + 20];
        let mut first = vec![1, 2, 3, 4, 5, 6];
        first.extend([6; 10]);
        first.extend([0xee; 4]); // between the rows: not touched
        assert_eq!(row(0), first);
        let mut last = vec![19, 20, 21, 22, 23, 24];
        last.extend([24; 10]);
        last.extend([0xee; 4]);
        assert_eq!(row(3), last);
        assert_eq!(row(15), last);
        let mut chroma = vec![101, 201, 102, 202, 103, 203];
        chroma.extend([103, 203].repeat(5));
        chroma.extend([0xee; 4]);
        assert_eq!(row(16), chroma);
        let mut chroma = vec![104, 204, 105, 205, 106, 206];
        chroma.extend([106, 206].repeat(5));
        chroma.extend([0xee; 4]);
        assert_eq!(row(17), chroma);
        assert_eq!(row(23), chroma);
    }

    #[test]
    fn an_image_that_cannot_be_is_refused() {
        let frame = I420 {
            width: 16,
            height: 16,
            data: vec![0; 384],
        };
        // As it should be.
        assert!(Layout::of(&image(16, 16, 16, 384), 16, 16).is_ok());
        // Fewer bytes than its planes need, by one.
        assert!(Layout::of(&image(16, 16, 16, 383), 16, 16).is_err());
        // Smaller than the surface.
        assert!(Layout::of(&image(16, 8, 16, 384), 16, 16).is_err());
        // Rows that overlap.
        assert!(Layout::of(&image(16, 16, 8, 384), 16, 16).is_err());
        // Not NV12.
        let mut other = image(16, 16, 16, 384);
        other.format.fourcc = 0x3032_3449;
        assert!(Layout::of(&other, 16, 16).is_err());
        // Numbers that do not fit a machine's.
        let mut huge = image(16, 16, 16, u32::MAX);
        huge.pitches = [u32::MAX; 3];
        huge.offsets = [u32::MAX; 3];
        assert!(Layout::of(&huge, 16, 16).is_err());
        // A mapping shorter than the image said is an error, not a
        // write past it.
        let layout = Layout::of(&image(16, 16, 16, 384), 16, 16).unwrap();
        assert!(layout.write(&mut [0u8; 100], &frame).is_err());
        // A picture larger than the surface.
        let large = I420 {
            width: 32,
            height: 16,
            data: vec![0; 768],
        };
        assert!(layout.write(&mut [0u8; 384], &large).is_err());
    }

    const STREAM: Stream = Stream {
        width: 1280,
        height: 720,
    };

    fn sets() -> Vec<u8> {
        [STREAM.sps(), STREAM.pps()].concat()
    }

    #[test]
    fn what_a_driver_made_is_brought_to_the_stream() {
        let slice = [0, 0, 1, 0x41, 0x9a, 0x02, 0x33];
        let idr = [0, 0, 0, 1, 0x65, 0x88, 0x80, 0x40];
        // A picture that follows another, with filler behind it and a
        // delimiter in front: only the slice is kept.
        let raw = [
            &[0, 0, 0, 1, 0x09, 0x30][..],
            &slice[..],
            &[0, 0, 0, 1, 0x0c, 0xff, 0xff, 0x80][..],
        ]
        .concat();
        assert_eq!(
            checked(&raw, false, &STREAM).unwrap(),
            [0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x33]
        );
        // A keyframe behind its parameter sets, and a note in between.
        let raw = [&sets()[..], &[0, 0, 1, 0x06, 0x05, 0x80][..], &idr[..]].concat();
        assert_eq!(
            checked(&raw, true, &STREAM).unwrap(),
            [&sets()[..], &idr[..]].concat()
        );
        // Nothing, or nothing but a delimiter: the picture was left out.
        assert_eq!(checked(&[], false, &STREAM).unwrap(), Vec::<u8>::new());
        assert!(
            checked(&[0, 0, 0, 1, 0x09, 0x30], true, &STREAM)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn what_is_not_the_stream_is_an_error() {
        let slice = [0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x33];
        let idr = [0, 0, 0, 1, 0x65, 0x88, 0x80, 0x40];
        // A keyframe without its parameter sets, or with one of them.
        assert!(checked(&idr, true, &STREAM).is_err());
        assert!(checked(&[&STREAM.sps()[..], &idr[..]].concat(), true, &STREAM).is_err());
        assert!(checked(&[&STREAM.pps()[..], &idr[..]].concat(), true, &STREAM).is_err());
        // The parameter sets behind the picture.
        assert!(checked(&[&idr[..], &sets()].concat(), true, &STREAM).is_err());
        // A keyframe that was not asked for, none that was.
        assert!(checked(&[&sets()[..], &idr[..]].concat(), false, &STREAM).is_err());
        assert!(checked(&slice, true, &STREAM).is_err());
        // Both in one.
        assert!(checked(&[&sets()[..], &idr[..], &slice[..]].concat(), true, &STREAM).is_err());
        // Data partitions, a forbidden bit.
        assert!(checked(&[0, 0, 1, 0x42, 0x80], false, &STREAM).is_err());
        assert!(checked(&[0, 0, 1, 0xc1, 0x80], false, &STREAM).is_err());
        // Too much.
        let mut large = slice.to_vec();
        large.resize(MAX_FRAME_BYTES + 1, 0x55);
        assert!(checked(&large, false, &STREAM).is_err());
        large.truncate(MAX_FRAME_BYTES);
        assert_eq!(
            checked(&large, false, &STREAM).unwrap().len(),
            MAX_FRAME_BYTES
        );
    }

    #[test]
    fn a_drivers_own_parameter_set_has_to_say_the_same() {
        let idr = [0, 0, 0, 1, 0x65, 0x88, 0x80, 0x40];
        let with = |sps: &[u8]| [sps, &STREAM.pps()[..], &idr[..]].concat();
        // Another size.
        let other = Stream {
            width: 1920,
            height: 1080,
        };
        assert!(checked(&with(&other.sps()), true, &STREAM).is_err());
        // Main profile.
        let mut main = STREAM.sps();
        main[5] = 77;
        assert!(checked(&with(&main), true, &STREAM).is_err());
        // Baseline that is not constrained.
        let mut plain = STREAM.sps();
        plain[6] = 0x80;
        assert!(checked(&with(&plain), true, &STREAM).is_err());
        // Another level changes nothing that matters.
        let mut level = STREAM.sps();
        level[7] = 51;
        assert!(checked(&with(&level), true, &STREAM).is_ok());
        // The software encoder's own set for this size says the same,
        // in its own words.
        let mut encoder = crate::Encoder::new(1280, 720, 30.0, 2_000_000).unwrap();
        let frame = I420 {
            width: 1280,
            height: 720,
            data: vec![128; 1280 * 720 * 3 / 2],
        };
        let key = encoder.encode_i420(&frame, true).unwrap();
        let theirs = nal::units(&key)
            .find(|unit| nal::unit_type(unit) == NAL_SPS)
            .unwrap();
        assert_ne!(Some(theirs), STREAM.sps().get(4..));
        match same_stream(theirs, &STREAM) {
            Ok(()) => {}
            // OpenH264 does not set the flag that says "constrained".
            Err(why) => assert!(why.contains("constrained baseline: false"), "{why}"),
        }
        // A set that says nothing of its colours is read as BT.709 at
        // this size, which the pictures are not: cut off before the VUI
        // it cannot be read at all.
        assert!(same_stream(&theirs[..theirs.len() / 2], &STREAM).is_err());
    }
}
