// The glass: a capsule to each zone of an edge, a panel that grows out of what opened it, the accent
// under what is active. **It is a lens, not a tint**: flat in the middle and rounded off at its rim, so
// the desktop is seen soft through the middle and is gathered, turned over and parted into colours along
// the rim; what shines there is the desktop around it and one light over the left shoulder.

cbuffer Frame : register(b0) {
    float2 size;   float s;     float born;
    float4 band;                               // each edge's thickness: top, left, right, bottom
    float3 bg;     float n_caps;
    float3 fg;     float n_marks;
    float3 accent; float n_panels;
    float4 caps[16];                           // l, t, r, b
    float4 marks[16];
    float4 panels[8];                          // where the body of a panel is now
    float4 panel_info[8];                      // its radius, how much of it is written, side, joined
    float4 panel_src[8];                       // its writing: the corner it is read from, its scale
    float4 figures;                            // where figures of glass are written (none: no width)
    float4 paper;                              // how large the writing's texture is; how much of the figures
                                               // has come, and one over what had when their relief was made
};
cbuffer Soften : register(b1) {
    float4 from_;                              // where on the source a pixel is read: its corner, a pixel's step
    float4 step_;                              // from one tap to the next, the mip, whether it is figures
                                               // (`ps_pane`: how opaque)
};
cbuffer Ring : register(b2) {
    float4 hole;                               // the window, on the ring's surface
    float2 at;     float2 screen;              // where that surface is on the monitor, and the monitor
    float3 tint;   float wide;                 // the tube's colour and thickness
    float radius;  float unit; float came; float shown;
    float wall;    float lap;  float2 none;    // whether the wallpaper is what lies under it
};
Texture2D content : register(t0);
Texture2D desk : register(t1);                 // the desktop under the shell, half its size, and its mips
Texture2D soft : register(t2);                 // the same out of focus
Texture2D relief : register(t3);               // how deep in a figure of glass a point is
SamplerState lin : register(s0);
SamplerState fine : register(s1);              // for what the rim squeezes in one direction only

struct V2P { float4 pos : SV_Position; };
V2P vs_full(uint id : SV_VertexID) {
    V2P o;
    o.pos = float4(id == 2 ? 3 : -1, id == 1 ? 3 : -1, 0, 1);
    return o;
}
float4 ps_clear(V2P i) : SV_Target { return 0; }

float sq(float x) { return x * x; }
float4 over(float4 a, float4 b) { return a + b * (1 - a.a); }
float4 pre(float3 c, float a) { a = saturate(a); return float4(c * a, a); }
float luma(float3 c) { return dot(c, float3(.2126, .7152, .0722)); }
// What a pixel knows of the glass: how far its rim is (inside: below 0), the way out of it, how far in the
// rim's curve reaches, and how much of it is a panel's.
struct Glass { float d; float2 out_; float curve; float panel; };

// A rounded box with corners a little fuller than a circle's, as good hardware has them; `way` out of it.
float box(float2 p, float4 b, float r, out float2 way) {
    float2 h = (b.zw - b.xy) * .5, c = p - (b.xy + b.zw) * .5, q = abs(c) - h;
    float most = min(h.x, h.y);
    r = min(r, most);
    q += r;
    float2 m = max(q, 0), to = c < 0 ? -1 : 1;
    if (q.x <= 0 || q.y <= 0) {
        way = to * (q.x > q.y ? float2(1, 0) : float2(0, 1));
        return max(q.x, q.y) - r;
    }
    if (r >= most - .5) {
        float l = length(m);
        way = to * m / l;
        return l - r;
    }
    float2 e = pow(m, 1.4);
    way = to * normalize(e);
    return pow(dot(e, m), 1 / 2.4) - r;
}
float4 cap_at(int i) {
    // They come down one after another, each with a small bounce.
    float4 c = caps[i];
    float t = saturate(born * 1.5 - .5 * (c.x + c.z) * .5 / size.x);
    float up = t >= 1 ? 0 : exp(-6 * t) * cos(8 * t);
    float dir = (c.y + c.w) * .5 < size.y * .5 ? -1 : 1;
    return c + float4(0, 1, 0, 1) * up * dir * (c.w - c.y + 10 * s);
}

// The rim's curve: no wider than the corner, or the field inside it would have a crease, and never so wide
// that the two rims of a low body meet: its middle is flat, and what is seen there is one clean tone.
float curve_of(float4 b, float r) { float low = min(b.z - b.x, b.w - b.y); return max(min(min(r * .94, low * .36), 24 * s), 1); }

Glass field(float2 p) {
    Glass a = { 1e5, float2(0, -1), 1, 0 };
    for (int i = 0; i < (int)n_caps; i++) {
        float4 c = cap_at(i);
        float2 way;
        float d = box(p, c, 1e4, way);
        if (d < a.d) { a.d = d; a.out_ = way; a.curve = curve_of(c, 1e4); }
    }
    for (int k = 0; k < (int)n_panels; k++) {
        float r = panel_info[k].x, soft = panel_info[k].w * 26 * s;
        float2 way;
        float d = box(p, panels[k], r, way);
        // A cubic joint: no visible seam. `h` is how much of the farther one there is in it.
        float t = soft < .01 ? 0 : max(soft - abs(a.d - d), 0) / soft, h = t * t * .5;
        float w = d < a.d ? 1 - h : h;
        a.d = min(a.d, d) - t * t * t * soft / 6;
        a.out_ = lerp(a.out_, way, w);
        a.curve = lerp(a.curve, curve_of(panels[k], r), w);
        a.panel = lerp(a.panel, 1, w);
    }
    a.out_ /= max(length(a.out_), 1e-3);
    return a;
}

// Noise under half a step of a colour: a dark slope shows no bands.
float grain(float2 p) { return (frac(52.9829189 * frac(dot(p, float2(.06711056, .00583715)))) - .5) / 255; }

// The light, and where a rim turned `n` catches it: the shoulder it comes over, and the far one.
static const float2 LIGHT = float2(-.53, -.848);
float glint(float2 n) {
    float l = dot(n, LIGHT);
    return pow(abs(l), 2.6) * (l > 0 ? 1 : .62);
}

// How far the glass moves what is under it, as a share of its depth: a rim round as a drop's, `t` of the
// way in, and Snell's law for glass of 1.5.
float bent(float t) {
    float u = min(1 - saturate(t), .999), slope = u / sqrt(1 - u * u), tan_ = u / 1.5 / sqrt(1 - u * u / 2.25);
    return (slope - tan_) / (1 + slope * tan_);
}

static float2 whole;                           // the monitor `p` is on
float3 under(float2 p, float lod) { return desk.SampleLevel(lin, p / whole, lod).rgb; }
// The desktop out of focus, through a cubic spline in four samples: nothing of its cells shows.
float3 frost(float2 p) {
    float2 n; soft.GetDimensions(n.x, n.y);
    float2 x = p / whole * n - .5, f = frac(x);
    x -= f;
    float2 g = 1 - f, a = g * g * g / 6, b = (4 - 6 * f * f + 3 * f * f * f) / 6, d = f * f * f / 6, c = 1 - a - b - d;
    float2 lo = a + b, hi = c + d, u = (x - .5 + b / lo) / n, v = (x + 1.5 + d / hi) / n;
    return (soft.SampleLevel(lin, u, 0).rgb * lo.x + soft.SampleLevel(lin, float2(v.x, u.y), 0).rgb * hi.x) * lo.y
         + (soft.SampleLevel(lin, float2(u.x, v.y), 0).rgb * lo.x + soft.SampleLevel(lin, v, 0).rgb * hi.x) * hi.y;
}
// Through a rim that is `curve` wide, turned `out_`, `t` of the way in: the desktop moved inward, sharp
// however much it is squeezed, and parted into colours the more it is bent.
float3 lens(float2 p, float2 out_, float t, float curve, float depth, float part) {
    float b = bent(t) * depth, squeeze = abs(1 - (b - bent(t + 1 / curve) * depth));
    float2 bend = -out_ * b, gx = out_ * max(squeeze, 1) / whole, gy = float2(-out_.y, out_.x) / whole;
    return float3(desk.SampleGrad(fine, (p + bend * (1 + part)) / whole, gx, gy).r,
                  desk.SampleGrad(fine, (p + bend) / whole, gx, gy).g,
                  desk.SampleGrad(fine, (p + bend * (1 - part)) / whole, gx, gy).b);
}
float3 vivid(float3 c, float k) { return max(lerp(luma(c).xxx, c, k), 0); }

// Out of focus, one way at a time: 25 taps of a bell in 13 samples. Of figures it takes how much of a point
// they cover: red, and nothing but red.
float4 ps_soften(V2P i) : SV_Target {
    float2 p = from_.xy + i.pos.xy * from_.zw;
    float4 sum = 0;
    float all = 0;
    for (int k = -6; k <= 6; k++) {
        float a = exp(-k * k * .11);
        sum += content.SampleLevel(lin, p + step_.xy * k * 2, step_.z) * a;
        all += a;
    }
    sum /= all;
    return step_.w > .5 ? saturate(sum.r - sum.g).xxxx : sum;
}

// A window under the glass, laid where it stands on the picture of the desktop: a pixel here is two by two
// of its own, and one sample between them is their mean. `step_.x`: how opaque it is.
float4 ps_pane(V2P i) : SV_Target { return content.SampleLevel(lin, from_.xy + i.pos.xy * from_.zw, 0) * step_.x; }

// **Figures of glass**: where the writing is red and nothing but red. The relief is made once for a time of
// day, so any figure of any face is a drop as round as its strokes; white writing among them stays writing.
float depth_at(float2 p) { return relief.SampleLevel(lin, (p - figures.xy) / (figures.zw - figures.xy), 0).r * paper.w; }
float4 figure(float2 p) {
    float4 w = content.SampleLevel(lin, p / paper.xy, 0);
    float m = saturate(w.r - w.g);
    float4 o = float4(0, 0, 0, (.34 * depth_at(p - float2(0, 9 * s)) + .10 * depth_at(p)) * paper.z * (1 - m));
    if (m > 0) {
        float e = 2 * s, h = depth_at(p);
        float2 g = float2(depth_at(p - float2(e, 0)) - depth_at(p + float2(e, 0)), depth_at(p - float2(0, e)) - depth_at(p + float2(0, e)));
        float2 n = g / max(length(g), 1e-4);
        float t = saturate((h - .47) * 1.95), u = 1 - t, lit = glint(n) * saturate(length(g) * 9);
        float3 mid = frost(p), c = lens(p, n, t, 13 * s, 26 * s, .06);
        c = lerp(c, mid, smoothstep(.25, 1, t) * .8);
        // It gathers light: brighter than what is behind it, in its own colour, never a grey veil.
        float l = max(luma(mid), .02), up = l + (.92 - l) * .30;
        c = vivid(c, 1.2) * min(up / l, 2.6) + max(up - l * 2.6, 0);
        c += lit * (.95 * smoothstep(.30, .0, t) + .26 * u) + .10 * smoothstep(.22, .0, t);
        c -= .10 * smoothstep(.0, .3, t) * smoothstep(.62, .3, t) * (1 - lit);
        o = over(pre(saturate(c + grain(p)), m), o);
    }
    return over(min(w.g, w.a).xxxx, over(float4(0, 0, 0, max(w.a - max(w.r, w.g), 0)), o));
}

// The body of the glass at `p`.
float3 body(float2 p, Glass a) {
    float t = saturate(-a.d / a.curve), u = 1 - t;
    float3 mid = frost(p), c = mid;
    if (t < 1) {
        // Gone well before the curve ends: a sharp picture half seen through a soft one is dirt.
        c = lerp(vivid(lens(p, a.out_, t, a.curve, a.curve * 1.55, .07), 1.3), c, smoothstep(.10, .65, t));
        // At its very rim glass is a mirror: the desktop around it.
        c = lerp(c, vivid(under(p + a.out_ * (4 + 14 * t) * s, 1.5), 1.4) * 1.15, .55 * u * u * u * u * u);
    }
    // White ink must read whatever lies below: what is bright is held down, by the soft picture, so that
    // the detail in it stands; what is dark is left as it is, with a breath of light in it.
    // (Luma alone calls a pure red dark, and grey words are lost on it.) Nothing is written on the rim.
    float l = max(luma(mid), .5 * max(mid.r, max(mid.g, mid.b))), low = .12, high = lerp(.225, .20, a.panel);
    float held = l < low ? l : low + (high - low) * (1 - exp((low - l) / (high - low)));
    float rim = u * u * u;
    held = lerp(held, min(l, held * 2.2), rim);
    c = min(c * (held + .01) / (l + .01), .72);
    // Held down, a tan is a brown: what was darkened gives up some of its colour, and what is dark is lifted
    // towards the rest, so that the flat of the glass is one even smoke with the desktop's hue in it.
    float dim = 1 - held / max(l, held), g = luma(c);
    float3 flat_ = g + (c - g) * (1.15 - .60 * dim);
    flat_ += (.245 - g) * .72;
    return lerp(flat_, c + .06 * (1 - held * 2), rim);
}

float4 ps_matter(V2P i) : SV_Target {
    float2 p = i.pos.xy;
    whole = size;
    if (p.x >= figures.x && p.y >= figures.y && p.x < figures.z && p.y < figures.w) return figure(p);
    Glass a = field(p);
    float in_ = saturate(.5 - a.d);
    float4 o = 0;

    // Lifted off the desktop: a wide soft shadow below and a close one all round.
    if (in_ < 1 && a.d < 40 * s) {
        float below = field(p - float2(0, 8 * s)).d;
        float cast_ = .22 * exp(-sq(max(below, 0) / (19 * s))) + .10 * exp(-sq(max(a.d, 0) / (3 * s)));
        o = float4(0, 0, 0, cast_ * smoothstep(.1, .6, born) * smoothstep(40 * s, 24 * s, a.d));
    }

    if (in_ > 0) {
        float3 c = body(p, a);
        float lit = glint(a.out_), away = saturate(dot(a.out_, -LIGHT)), k = min(a.curve / (14 * s), 1);
        c *= 1 - .20 * k * exp(-sq((a.d + 4.2 * s * k) / (2.6 * s * k)));             // the rim's own shade, which gives it a thickness
        c += .10 * k * away * away * vivid(frost(p), 1.6) / max(luma(frost(p)), .25)  // light that went through, gathered at the far side
             * exp(-sq((a.d + 8 * s * k) / (4 * s * k)));
        c += (.10 + .80 * lit) * smoothstep(-1.9 * s, -.5 * s, a.d);                  // the hairline the light runs along
        c += (.02 + .16 * lit) * exp(a.d / (4.5 * s));                                // and what of it spills inside
        c += grain(p);
        o = over(pre(saturate(c), in_), o);
    }

    // Under what is active: the accent, a drop of coloured glass of the same family.
    for (int m = 0; m < (int)n_marks; m++) {
        float2 way;
        float d = box(p, marks[m], 1e4, way), in_m = saturate(.5 - d) * smoothstep(.45, .8, born);
        if (in_m <= 0) continue;
        float lit = glint(way), y = (p.y - marks[m].y) / (marks[m].w - marks[m].y);
        float3 c = accent * lerp(1.06, .94, y) + (.10 + .42 * lit) * saturate(1 + d / (1.2 * s)) + .14 * lit * exp(d / (3.5 * s));
        o = over(pre(saturate(c), in_m), o);
    }

    // What is written: the band as it stands; a panel's with its body, never outside it.
    float2 src = p;
    float ink_ = smoothstep(.45, .85, born);
    bool inside = p.y >= band.x && p.x >= band.y && p.x < size.x - band.z && p.y < size.y - band.w;
    if (inside) {
        ink_ = 0;
        for (int k = 0; k < (int)n_panels; k++) {
            float2 way;
            float w = saturate(.5 - box(p, panels[k], panel_info[k].x, way));
            if (w <= 0) continue;
            src = panel_src[k].xy + (p - panels[k].xy) / panel_src[k].z;
            ink_ = w * panel_info[k].y;
        }
    }
    o = over(content.SampleLevel(lin, src / paper.xy, 0) * ink_, o);
    return min(o, saturate(o.a));
}

// **The focus ring**: a tube of coloured glass bent round the window. `came`: how much of it has arrived;
// the light goes round it as it does.
float4 ps_ring(V2P i) : SV_Target {
    float2 p = i.pos.xy, c0 = (hole.xy + hole.zw) * .5, q = abs(p - c0) - (hole.zw - hole.xy) * .5 + radius;
    float2 m = max(q, 0), to = p < c0 ? -1 : 1, n;
    float d;
    // Round where the window is, square where it is square.
    if (radius > .5 && q.x > 0 && q.y > 0) { d = length(m) - radius; n = to * m / max(length(m), 1e-3); }
    else { d = max(q.x, q.y) - radius; n = to * (q.x > q.y ? float2(1, 0) : float2(0, 1)); }
    whole = screen;
    float in_ = saturate(d + lap + .5) * saturate(wide - d + .5);
    float up = saturate(came);
    // A breath of its colour, and a shade, on what is around.
    float o_ = max(d - wide, 0) / unit;
    float4 o = d > 0 ? over(pre(tint, .34 * up * exp(-o_ * .62)), float4(0, 0, 0, .22 * exp(-o_ * .45))) * smoothstep(6, 3.5, o_) : 0;
    if (in_ > 0) {
        float x = clamp(2 * d / wide - 1, -.98, .98), side = x < 0 ? -1 : 1, t = 1 - abs(x), z = sqrt(1 - x * x);
        // Where it lies over other windows the glass has only its own colour to show.
        float3 u = lerp(tint * .6, lens(p + at, n * side, t, wide * .5, wide * 1.8, .10), wall);
        // Coloured through: thin at its sides and clear there, deep in the middle.
        float3 c = lerp(vivid(u, 1.35), tint * (.42 + .85 * luma(u)), .34 + .34 * z) + tint * .12;
        // It is round: a light along its shoulder, a weaker one along its foot, its sides in shade.
        float a = (1 - came) * 2.6, sa, ca;
        sincos(a, sa, ca);
        float2 from = float2(LIGHT.x * ca - LIGHT.y * sa, LIGHT.x * sa + LIGHT.y * ca);
        float facing = dot(n, from), lie = .52 * sign(facing);
        c *= .62 + .46 * z;
        c = lerp(c, 1, (.30 + .65 * abs(facing)) * exp(-sq((x - lie) * wide / (1.15 * unit))) * (facing > 0 ? 1 : .8));
        c += tint * .50 * exp(-sq((x + lie * 1.1) * wide / (1.9 * unit)));                // what went through gathers across from it
        float a_ = lerp(.88, 1, wall);
        o = over(pre(saturate(c), in_ * a_), o * (1 - in_));
    }
    return min(o, saturate(o.a)) * shown;
}
