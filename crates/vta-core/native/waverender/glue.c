/* The app's side of the plugin's WaveRender code (wr_extract.c, copied from vtatheme by
 * scripts/sync_wave_renderer.py): what that code needs from the Vita, stood in for on a PC, and a
 * small API for vta-core's waverender.rs. Like the plugin's own PC test harness. */

#include <stdlib.h>
#include <string.h>
#include <stddef.h>
#include <math.h>

#if defined(_MSC_VER) && !defined(__clang__)
#define __attribute__(x)
#define __builtin_sqrtf sqrtf
#define __builtin_sinf sinf
#define __sync_synchronize() ((void)0) /* the preview draws on one thread */
#endif

#define sceClibMemset memset
#define sceClibMemcpy memcpy
#include "vta.h"
#include "vmath.h"

/* the fields of the plugin's vta_video that the drawing code uses */
typedef struct vta_video {
	int w, h;
	float fps;
	vta_wavefx wf;
	vta_wrstate ws;
	unsigned char *scratch;
	vta_wavefx mo_from, mo_to, mo_req;
	float mo_t0, mo_secs, mo_req_secs;
	int morphing;
	float psp_off;
	volatile unsigned mo_seq, mo_seen;
} vta_video;

/* the music the preview plays along to (all quiet unless the app sets some) */
static vta_music M;
const vta_music *music_frame(float dt) {
	(void)dt;
	return &M;
}
float music_band(const vta_music *m, int band) {
	switch (band) {
	case MB_LEVEL: return m->level;
	case MB_BASS: return m->bass;
	case MB_MID: return m->mid;
	case MB_TREBLE: return m->treble;
	case MB_BEAT: return m->beat;
	case MB_PEAK: return m->peak;
	default: return band >= MB_BAR0 && band < MB_BAR0 + MUSIC_BARS ? m->bars[band - MB_BAR0] : 0.0f;
	}
}
int vta_music_on(int what) {
	(void)what;
	return 1;
}

/* the start-up clock: the app sets where it is (the plugin's runs from when the wave shows) */
static int intro_kind_now;
static float intro_e_now = -1.0f;
float vta_intro_time(int kind) {
	return kind && kind == intro_kind_now ? intro_e_now : -1.0f;
}
void vta_intro_hold(int kind) {
	(void)kind; /* the app sets the clock itself */
}
void vta_app_wr_intro(int kind, float e) {
	intro_kind_now = kind, intro_e_now = e;
}

/* the sharp specks of the frame drawn last (the plugin keeps a list per picture) */
static vta_star app_stars[VTA_STARS];
static vta_star *wr_stars_for(vta_video *v, const unsigned char *pix) {
	(void)v, (void)pix;
	return app_stars;
}
void vta_app_wr_stars(float *out) {
	for (int i = 0; i < VTA_STARS; i++)
		out[5 * i] = app_stars[i].x, out[5 * i + 1] = app_stars[i].y, out[5 * i + 2] = app_stars[i].a,
		              out[5 * i + 3] = app_stars[i].r, out[5 * i + 4] = app_stars[i].g;
}

#include "wr_extract.c"

/* The structs' sizes and a few offsets, so the Rust side can check its copies match. */
void vta_app_wr_layout(int *o) {
	o[0] = (int)sizeof(vta_wlayer);
	o[1] = (int)offsetof(vta_wlayer, color);
	o[2] = (int)offsetof(vta_wlayer, glow_music);
	o[3] = (int)sizeof(vta_wavefx);
	o[4] = (int)offsetof(vta_wavefx, layer);
	o[5] = (int)sizeof(vta_skyfx);
	o[6] = (int)offsetof(vta_wlayer, spd_music);
}

void *vta_app_wr_new(const vta_wavefx *g, float fps) {
	vta_video *v = (vta_video *)calloc(1, sizeof(vta_video));
	if (!v)
		return NULL;
	v->w = g->pw;
	v->h = g->ph;
	v->fps = fps;
	v->wf = *g;
	v->scratch = (unsigned char *)malloc((size_t)(v->w * v->h));
	if (!v->scratch) {
		free(v);
		return NULL;
	}
	return v;
}

/* New settings for a running wave (same picture size): it carries on from where it is. */
void vta_app_wr_set(void *p, const vta_wavefx *g) {
	vta_video *v = (vta_video *)p;
	v->wf = *g;
	v->morphing = 0;
}

/* Another page's WaveRender takes this one over: it becomes g over secs, by the plugin's own
 * morph (vta_video_morph). 0 when it can (the same picture size), else -1. */
int vta_app_wr_morph(void *p, const vta_wavefx *g, float secs) {
	vta_video *v = (vta_video *)p;
	if (!v || g->ph != v->wf.ph || (g->pw > 480 ? 480 : g->pw < 16 ? 16 : g->pw) != v->wf.pw)
		return -1;
	v->mo_req = *g;
	v->mo_req_secs = secs;
	v->mo_seq += 2; /* a new request (even: not being written) */
	return 0;
}

void vta_app_wr_music(int playing, float level, float bass, float mid, float treble, float beat, float peak,
                      const float *bars) {
	M.playing = playing;
	M.level = level, M.bass = bass, M.mid = mid, M.treble = treble, M.beat = beat, M.peak = peak;
	for (int i = 0; i < MUSIC_BARS; i++)
		M.bars[i] = bars ? bars[i] : 0.0f;
}

/* Frame f (at the wave's fps) as straight RGBA, w x h (the picture's own size). */
void vta_app_wr_frame(void *p, int f, unsigned char *rgba) {
	vta_video *v = (vta_video *)p;
	unsigned char pal[1024];
	unsigned char *pix = (unsigned char *)malloc((size_t)(v->w * v->h));
	if (!pix)
		return;
	wave_frame(v, f, pal, pix);
	for (int i = 0; i < v->w * v->h; i++)
		memcpy(rgba + 4 * i, pal + 4 * pix[i], 4);
	free(pix);
}

void vta_app_wr_free(void *p) {
	vta_video *v = (vta_video *)p;
	if (v) {
		free(v->scratch);
		free(v);
	}
}
