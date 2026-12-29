/* Kleine C-Schicht um FFmpeg für SynqX (Linux).
 * Ein Bild (Annex B, H.264 oder H.265) rein, fertiges RGBA-Bild raus.
 * Die Rust-Seite (ffmpeg.rs) braucht so keine FFmpeg-Strukturen zu kennen.
 * Lizenz: GPL-3.0-or-later (wie SynqX). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

#include <libavcodec/avcodec.h>
#include <libavutil/frame.h>
#include <libavutil/hwcontext.h>
#include <libavutil/imgutils.h>
#include <libavutil/pixdesc.h>
#include <libavutil/cpu.h>
#include <libavutil/opt.h>
#include <libswscale/swscale.h>

typedef struct synqx_dec {
    AVCodecContext *ctx;
    AVPacket *pkt;
    AVFrame *frame;     /* vom Decoder */
    AVFrame *sw;        /* aus dem Grafikspeicher geholt */
    AVFrame *last;      /* neuestes fertiges Bild (Verweis) */
    int have_last;
    struct SwsContext *sws;
    int sws_w, sws_h, sws_tw, sws_th, sws_fmt, sws_range, sws_space;
    uint8_t *rgba;
    size_t rgba_size;
    enum AVPixelFormat hw_fmt;
    int hw;
} synqx_dec;

static enum AVPixelFormat pick_format(AVCodecContext *ctx, const enum AVPixelFormat *fmts) {
    synqx_dec *d = ctx->opaque;
    for (const enum AVPixelFormat *p = fmts; *p != AV_PIX_FMT_NONE; p++) {
        if (d && d->hw && *p == d->hw_fmt) return *p;
    }
    /* Grafikkarte nicht möglich: erstes Software-Format nehmen */
    for (const enum AVPixelFormat *p = fmts; *p != AV_PIX_FMT_NONE; p++) {
        const AVPixFmtDescriptor *desc = av_pix_fmt_desc_get(*p);
        if (desc && !(desc->flags & AV_PIX_FMT_FLAG_HWACCEL)) {
            if (d) d->hw = 0;
            return *p;
        }
    }
    return AV_PIX_FMT_NONE;
}

static void set_err(char *err, int len, const char *msg, int code) {
    if (!err || len <= 0) return;
    char buf[128] = "";
    if (code) av_strerror(code, buf, sizeof(buf));
    snprintf(err, (size_t) len, "%s%s%s", msg, code ? ": " : "", buf);
}

void synqx_dec_close(synqx_dec *d) {
    if (!d) return;
    if (d->ctx) avcodec_free_context(&d->ctx);
    av_packet_free(&d->pkt);
    av_frame_free(&d->frame);
    av_frame_free(&d->sw);
    av_frame_free(&d->last);
    if (d->sws) sws_freeContext(d->sws);
    free(d->rgba);
    free(d);
}

/* hevc: 1 = H.265, 0 = H.264. use_hw: vorgesehen für Dekodierung auf der Grafikkarte, derzeit
 * ohne Wirkung (Software-Dekodierung). */
synqx_dec *synqx_dec_open(int hevc, int use_hw, char *err, int errlen) {
    const AVCodec *codec = avcodec_find_decoder(hevc ? AV_CODEC_ID_HEVC : AV_CODEC_ID_H264);
    if (!codec) {
        set_err(err, errlen, hevc ? "kein H.265-Decoder" : "kein H.264-Decoder", 0);
        return NULL;
    }
    synqx_dec *d = calloc(1, sizeof(*d));
    if (!d) return NULL;
    d->ctx = avcodec_alloc_context3(codec);
    d->pkt = av_packet_alloc();
    d->frame = av_frame_alloc();
    d->sw = av_frame_alloc();
    d->last = av_frame_alloc();
    if (!d->ctx || !d->pkt || !d->frame || !d->sw || !d->last) {
        set_err(err, errlen, "kein Speicher", 0);
        synqx_dec_close(d);
        return NULL;
    }
    d->ctx->opaque = d;
    /* geringe Verzögerung: jedes Bild sofort ausgeben, nur Slice-Threads (Frame-Threads puffern Bilder) */
    d->ctx->flags |= AV_CODEC_FLAG_LOW_DELAY;
    d->ctx->flags2 |= AV_CODEC_FLAG2_FAST;
    d->ctx->thread_type = FF_THREAD_SLICE;
    d->ctx->thread_count = 0;
    d->hw_fmt = AV_PIX_FMT_NONE;
    (void) use_hw;
    d->ctx->get_format = pick_format;
    int r = avcodec_open2(d->ctx, codec, NULL);
    if (r < 0) {
        set_err(err, errlen, "Decoder startet nicht", r);
        synqx_dec_close(d);
        return NULL;
    }
    return d;
}

int synqx_dec_hw(const synqx_dec *d) { return d && d->hw; }

/* Ein Paket dekodieren. Rückgabe: 1 = neues Bild fertig, 0 = noch keins, < 0 = Fehler */
int synqx_dec_decode(synqx_dec *d, const uint8_t *data, int len, char *err, int errlen) {
    if (!d || !data || len <= 0) return 0;
    if (av_new_packet(d->pkt, len) < 0) return -1;
    memcpy(d->pkt->data, data, (size_t) len);
    int r = avcodec_send_packet(d->ctx, d->pkt);
    av_packet_unref(d->pkt);
    if (r < 0 && r != AVERROR(EAGAIN)) {
        set_err(err, errlen, "Paket abgelehnt", r);
        return r;
    }
    int got = 0;
    for (;;) {
        r = avcodec_receive_frame(d->ctx, d->frame);
        if (r == AVERROR(EAGAIN) || r == AVERROR_EOF) break;
        if (r < 0) {
            set_err(err, errlen, "Dekodierfehler", r);
            return got ? 1 : r;
        }
        av_frame_unref(d->last);
        av_frame_move_ref(d->last, d->frame);
        d->have_last = 1;
        got = 1;
    }
    return got;
}

/* gehört uns und bleibt bestehen */
static void keep_buffer(void *opaque, uint8_t *data) {
    (void) opaque;
    (void) data;
}

/* Neuestes Bild als RGBA (Zeilenabstand = Breite * 4). Gültig bis zum nächsten Aufruf. */
int synqx_dec_rgba(synqx_dec *d, int tw, int th, const uint8_t **out, int *w, int *h, char *err, int errlen) {
    if (!d || !d->have_last) return 0;
    AVFrame *src = d->last;
    if (src->hw_frames_ctx) {
        av_frame_unref(d->sw);
        int r = av_hwframe_transfer_data(d->sw, src, 0);
        if (r < 0) {
            set_err(err, errlen, "Bild aus der Grafikkarte holen", r);
            return r;
        }
        av_frame_copy_props(d->sw, src);
        src = d->sw;
    }
    int fw = src->width, fh = src->height;
    /* Größe im Fenster; ohne Angabe oder beim Vergrößern bleibt das Bild, wie es ist */
    if (tw <= 0 || th <= 0 || tw >= fw || th >= fh) { tw = fw; th = fh; }
    /* sichtbarer Bereich (Crop aus dem SPS ist schon angewendet) */
    /* Das iPhone gibt „Vollbereich“ (0-255) im Video an. Ohne Angabe gilt laut Norm 16-235 (manche
     * Android-Handys), sonst wirkt das Bild flach und grau. Bei H.265 meldet FFmpeg das auch ohne Angabe so. */
    int range = src->color_range == AVCOL_RANGE_JPEG;
    int space = src->colorspace == AVCOL_SPC_BT470BG || src->colorspace == AVCOL_SPC_SMPTE170M ? SWS_CS_ITU601 : SWS_CS_ITU709;
    if (!d->sws || d->sws_w != fw || d->sws_h != fh || d->sws_tw != tw || d->sws_th != th || d->sws_fmt != src->format || d->sws_range != range || d->sws_space != space) {
        if (d->sws) sws_freeContext(d->sws);
        int same = tw == fw && th == fh;
        d->sws = sws_alloc_context();
        if (d->sws) {
            av_opt_set_int(d->sws, "srcw", fw, 0);
            av_opt_set_int(d->sws, "srch", fh, 0);
            av_opt_set_int(d->sws, "src_format", src->format, 0);
            av_opt_set_int(d->sws, "dstw", tw, 0);
            av_opt_set_int(d->sws, "dsth", th, 0);
            av_opt_set_int(d->sws, "dst_format", AV_PIX_FMT_RGBA, 0);
            av_opt_set_int(d->sws, "sws_flags", same ? SWS_POINT : SWS_LANCZOS, 0);
            /* Verkleinern kostet mehr als nur die Farben umzurechnen: auf mehrere Kerne verteilen */
            av_opt_set_int(d->sws, "threads", same ? 1 : FFMIN(4, av_cpu_count()), 0);
            if (sws_init_context(d->sws, NULL, NULL) < 0) {
                sws_freeContext(d->sws);
                d->sws = NULL;
            }
        }
        if (!d->sws) {
            set_err(err, errlen, "Farbumrechnung nicht möglich", 0);
            return -1;
        }
        const int *coefs = sws_getCoefficients(space);
        sws_setColorspaceDetails(d->sws, coefs, range, sws_getCoefficients(SWS_CS_DEFAULT), 1, 0, 1 << 16, 1 << 16);
        d->sws_w = fw;
        d->sws_h = fh;
        d->sws_tw = tw;
        d->sws_th = th;
        d->sws_fmt = src->format;
        d->sws_range = range;
        d->sws_space = space;
    }
    size_t need = (size_t) tw * (size_t) th * 4;
    if (need > d->rgba_size) {
        free(d->rgba);
        d->rgba = malloc(need);
        if (!d->rgba) {
            d->rgba_size = 0;
            return -1;
        }
        d->rgba_size = need;
    }
    int r;
    if (tw == fw && th == fh) {
        uint8_t *dst[4] = { d->rgba, NULL, NULL, NULL };
        int dst_stride[4] = { tw * 4, 0, 0, 0 };
        r = sws_scale(d->sws, (const uint8_t *const *) src->data, src->linesize, 0, fh, dst, dst_stride);
    } else {
        /* nur dieser Weg nutzt mehrere Kerne */
        AVFrame *o = av_frame_alloc();
        if (!o) return -1;
        o->buf[0] = av_buffer_create(d->rgba, need, keep_buffer, NULL, 0);
        o->data[0] = d->rgba;
        o->linesize[0] = tw * 4;
        o->width = tw;
        o->height = th;
        o->format = AV_PIX_FMT_RGBA;
        r = o->buf[0] ? sws_scale_frame(d->sws, o, src) : -1;
        av_frame_free(&o);
    }
    if (r < 0) {
        set_err(err, errlen, "Bild umrechnen", r);
        return r;
    }
    *out = d->rgba;
    *w = tw;
    *h = th;
    return 1;
}

/* Größe des neuesten Bildes, wie es das Gerät geschickt hat. 0 = noch keins */
int synqx_dec_size(const synqx_dec *d, int *w, int *h) {
    if (!d || !d->have_last) return 0;
    *w = d->last->width;
    *h = d->last->height;
    return 1;
}

/* Sind die Grundfarben des neuesten Bildes Display P3 statt sRGB? */
int synqx_dec_p3(const synqx_dec *d) {
    return d && d->have_last && (d->last->color_primaries == AVCOL_PRI_SMPTE432 || d->last->color_primaries == AVCOL_PRI_SMPTE431);
}

/* Kann diese FFmpeg-Version H.265? (fest eingebaut, also immer ja) */
int synqx_dec_hevc_available(void) { return avcodec_find_decoder(AV_CODEC_ID_HEVC) != NULL; }
