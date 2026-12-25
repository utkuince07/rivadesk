// libvpx'in yapıları sürüme bağlı olduğundan Rust'a yalnızca bu küçük yüz açılır.
#include "vpx/vp8cx.h"
#include "vpx/vp8dx.h"
#include "vpx/vpx_decoder.h"
#include "vpx/vpx_encoder.h"

void *malloc(size_t);
void free(void *);
void *memset(void *, int, size_t);

typedef struct {
  vpx_codec_ctx_t ctx;
  vpx_codec_enc_cfg_t cfg;
  unsigned max_q;
} rv_enc;

// Çok yavaş hatta akıcılık keskinlikten önce gelir; duran yerler zaten sonra keskinleşir.
static unsigned worst(unsigned kbps, unsigned max_q) { return kbps < 1000 ? 63 : max_q; }

void rv_enc_free(rv_enc *e) {
  if (!e) return;
  vpx_codec_destroy(&e->ctx);
  free(e);
}

rv_enc *rv_enc_new(unsigned w, unsigned h, unsigned threads, unsigned kbps, unsigned max_q) {
  rv_enc *e = malloc(sizeof(*e));
  if (!e) return 0;
  memset(e, 0, sizeof(*e));
  vpx_codec_iface_t *vp9 = vpx_codec_vp9_cx();
  vpx_codec_enc_cfg_t *c = &e->cfg;
  if (vpx_codec_enc_config_default(vp9, c, 0)) goto fail;
  c->g_w = w;
  c->g_h = h;
  c->g_threads = threads;
  c->g_timebase.num = 1;
  c->g_timebase.den = 1000;
  c->g_lag_in_frames = 0;
  c->g_error_resilient = 0;
  c->g_pass = VPX_RC_ONE_PASS;
  c->rc_end_usage = VPX_CBR;
  c->rc_target_bitrate = kbps;
  // Hareketliyken gözün seçemeyeceği inceliğe bit ve işlemci harcanmaz; durunca zaten keskinleşir.
  c->rc_min_quantizer = max_q > 50 ? 20 : 6;
  e->max_q = max_q;
  c->rc_max_quantizer = worst(kbps, max_q);
  c->rc_undershoot_pct = 50;
  c->rc_overshoot_pct = 50;
  c->rc_buf_sz = 600;
  c->rc_buf_initial_sz = 300;
  c->rc_buf_optimal_sz = 400;
  c->rc_dropframe_thresh = 0;
  c->rc_resize_allowed = 0;
  // Bağlantı güvenilir: ara anahtar kareye gerek yok.
  c->kf_mode = VPX_KF_DISABLED;
  if (vpx_codec_enc_init(&e->ctx, vp9, c, 0)) goto fail;
  unsigned tiles = 0;
  while (tiles < 3 && (2u << tiles) <= threads) tiles++;
  if (vpx_codec_control(&e->ctx, VP8E_SET_CPUUSED, 9) ||
      vpx_codec_control(&e->ctx, VP9E_SET_TILE_COLUMNS, tiles) ||
      vpx_codec_control(&e->ctx, VP9E_SET_ROW_MT, 1) ||
      vpx_codec_control(&e->ctx, VP9E_SET_AQ_MODE, 3) ||
      // Kenar yumuşatma ekran yazılarını bozar, kodlamanın üçte birini, çözmenin yarısını yer.
      vpx_codec_control(&e->ctx, VP9E_SET_DISABLE_LOOPFILTER, 2) ||
      vpx_codec_control(&e->ctx, VP9E_SET_TUNE_CONTENT, VP9E_CONTENT_SCREEN) ||
      vpx_codec_control(&e->ctx, VP8E_SET_MAX_INTRA_BITRATE_PCT, 600)) {
    rv_enc_free(e);
    return 0;
  }
  return e;
fail:
  free(e);
  return 0;
}

int rv_enc_rate(rv_enc *e, unsigned kbps) {
  e->cfg.rc_target_bitrate = kbps;
  e->cfg.rc_max_quantizer = worst(kbps, e->max_q);
  return vpx_codec_enc_config_set(&e->ctx, &e->cfg);
}

// yuv: sıkı I420; renk düzlemleri yukarı yuvarlanmış yarı boyutta. Çıktı bir sonraki çağrıya dek geçerli.
int rv_enc_frame(rv_enc *e, unsigned char *yuv, long long pts, unsigned ms, const void **out, size_t *len) {
  unsigned w = e->cfg.g_w, h = e->cfg.g_h, cw = (w + 1) / 2, ch = (h + 1) / 2;
  vpx_image_t img;
  if (!vpx_img_wrap(&img, VPX_IMG_FMT_I420, w, h, 1, yuv)) return -1;
  img.planes[0] = yuv;
  img.planes[1] = yuv + (size_t)w * h;
  img.planes[2] = img.planes[1] + (size_t)cw * ch;
  img.stride[0] = w;
  img.stride[1] = img.stride[2] = cw;
  img.cs = VPX_CS_BT_709;
  img.range = VPX_CR_FULL_RANGE;
  if (vpx_codec_encode(&e->ctx, &img, pts, ms, 0, VPX_DL_REALTIME)) return -1;
  vpx_codec_iter_t it = 0;
  const vpx_codec_cx_pkt_t *p;
  *len = 0;
  while ((p = vpx_codec_get_cx_data(&e->ctx, &it))) {
    if (p->kind != VPX_CODEC_CX_FRAME_PKT) continue;
    if (*len) return -1;
    *out = p->data.frame.buf;
    *len = p->data.frame.sz;
  }
  return *len ? 0 : -1;
}

void rv_dec_free(vpx_codec_ctx_t *d) {
  if (!d) return;
  vpx_codec_destroy(d);
  free(d);
}

vpx_codec_ctx_t *rv_dec_new(unsigned threads) {
  vpx_codec_ctx_t *d = malloc(sizeof(*d));
  if (!d) return 0;
  memset(d, 0, sizeof(*d));
  vpx_codec_dec_cfg_t cfg = { threads, 0, 0 };
  if (vpx_codec_dec_init(d, vpx_codec_vp9_dx(), &cfg, 0)) {
    free(d);
    return 0;
  }
  return d;
}

// Yalnızca beklenen boyutta 8 bit I420 kabul edilir. Düzlemler bir sonraki çağrıya dek geçerli.
int rv_dec_frame(vpx_codec_ctx_t *d, const unsigned char *data, unsigned len, unsigned w, unsigned h,
                 const unsigned char *planes[3], int strides[3]) {
  // Boyut, bellek ayrılmadan önce başlıktan denetlenir; ara karelerde bu bilgi yoktur.
  vpx_codec_stream_info_t si;
  memset(&si, 0, sizeof(si));
  si.sz = sizeof(si);
  if (vpx_codec_peek_stream_info(vpx_codec_vp9_dx(), data, len, &si) == VPX_CODEC_OK && si.is_kf &&
      (si.w != w || si.h != h))
    return -1;
  if (vpx_codec_decode(d, data, len, 0, 0)) return -1;
  vpx_codec_iter_t it = 0;
  vpx_image_t *img = vpx_codec_get_frame(d, &it);
  if (!img || img->fmt != VPX_IMG_FMT_I420 || img->d_w != w || img->d_h != h) return -1;
  for (int i = 0; i < 3; i++) {
    planes[i] = img->planes[i];
    strides[i] = img->stride[i];
  }
  return 0;
}
