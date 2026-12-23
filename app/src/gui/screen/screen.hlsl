// The window: one quad per shape, tile or letter, all from this one shader.
// Boxes, rings, shadows and the start page's background are distance
// functions evaluated at the pixel, so they are exact at any scale; letters
// and icons are coverage made for the very pixels they land on.
// Compiled ahead of time into screen.vs.cso and screen.ps.cso (build.ps1).

cbuffer Frame : register(b0)
{
    float2 Target;    // the window, px
    float Dpi;        // device px per logical px
    float Blur;       // radius of the page's vertical blur, px
    float4 Area;      // the page: x0, y0, x1, y1
    // The start page's background.
    float2 Pointer;   // px in the page; far away when the pointer is elsewhere
    float Light;      // how strongly the pointer lights things up, 0..1
    float Fade;       // of the background, 0..1
    float3 Ground;    // the page's own background colour
    uint Backdrop;    // 0 none, 1 orbit, 2 flower, 3 dots
    float3 Ink;       // lines
    float Strength;
    float3 Spark;     // second colour
    float Time;       // seconds of motion
};

Texture2D<float> Glyphs : register(t0);
Texture2D<float4> Sprites : register(t1);
Texture2DArray<float4> Tiles : register(t2);
Texture2D<float4> Painted : register(t3);
Texture2D<float4> Page : register(t4);
Texture2D<float4> Old : register(t5);

struct Quad
{
    float4 rect : RECT;     // px: x, y, w, h
    float4 clip : CLIP;     // px: x0, y0, x1, y1
    float4 shape : SHAPE;
    float4 p : PARAMS;
    float4 color : COLOR0;  // straight alpha
    float4 other : COLOR1;
    uint2 kind : KIND;      // what it is, and its tile
};

struct Pixel
{
    float4 at : SV_Position;
    nointerpolation float4 rect : RECT;
    nointerpolation float4 clip : CLIP;
    nointerpolation float4 shape : SHAPE;
    nointerpolation float4 p : PARAMS;
    nointerpolation float4 color : COLOR0;
    nointerpolation float4 other : COLOR1;
    nointerpolation uint2 kind : KIND;
};

Pixel VS(Quad q, uint v : SV_VertexID)
{
    Pixel o;
    float2 px = q.rect.xy + float2(v & 1, v >> 1) * q.rect.zw;
    o.at = float4(px.x / Target.x * 2.0 - 1.0, 1.0 - px.y / Target.y * 2.0, 0, 1);
    o.rect = q.rect;
    o.clip = q.clip;
    o.shape = q.shape;
    o.p = q.p;
    o.color = q.color;
    o.other = q.other;
    o.kind = q.kind;
    return o;
}

static const float Tau = 6.28318531;

float2 Turn(float2 p, float a)
{
    float s, c;
    sincos(a, s, c);
    return float2(c * p.x + s * p.y, c * p.y - s * p.x);
}

float Hash(float2 p)
{
    float3 q = frac(p.xyx * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}

// Coverage of a hairline: distance to it and its width, both in px.
float Hair(float d, float w)
{
    return saturate(0.5 + w * 0.5 - abs(d));
}

// A star with four hollow sides, tips at r.
float Star(float2 p, float r)
{
    float2 q = sqrt(abs(p));
    float s = q.x + q.y;
    return s * s - r;
}

float Ellipse(float2 p, float2 r)
{
    float a = length(p / r);
    return a * (a - 1.0) / max(length(p / (r * r)), 1e-5);
}

// Specks drifting upwards, at most one in a cell.
float Dust(float2 p, float t)
{
    p.y += t * 1.6;
    float2 cell = floor(p / 64.0);
    float a = Hash(cell);
    float2 at = 8.0 + 48.0 * float2(Hash(cell + 17.3), Hash(cell + 41.7));
    float r = 0.45 + 0.8 * Hash(cell + 7.9);
    float d = length(p - cell * 64.0 - at) - r;
    return step(0.35, a) * saturate(0.5 - d * Dpi) * (0.32 + 0.2 * sin(t * 0.9 + a * 40.0));
}

float Orbit(float2 px, float2 p, float unit, float w)
{
    float r = length(p), sum = 0.0;
    // Twelve turning circles through the centre, and two around them.
    float2 q = Turn(p, Time * 0.0419);
    [unroll] for (int i = 0; i < 12; i++)
    {
        float2 c;
        sincos(i * Tau / 12.0, c.x, c.y);
        sum += Hair((length(q - c * 114.0) - 114.0) * unit, w) * 0.11;
    }
    sum += (Hair((r - 230.0) * unit, w) + Hair((r - 237.0) * unit, w)) * 0.15;
    // The dial turns the other way.
    q = Turn(p, -Time * 0.0236);
    sum += (Hair((r - 274.0) * unit, w) + Hair((r - 300.0) * unit, w)) * 0.19;
    [unroll] for (int k = 0; k < 3; k++)
        sum += Hair(Ellipse(Turn(q, k * Tau / 3.0), float2(158.0, 375.0)) * unit, w) * 0.13;
    float a = atan2(q.y, q.x);
    float n = round(a / Tau * 180.0);
    float m = abs(n);
    float major = fmod(m, 15.0) < 0.5 ? 1.0 : 0.0, five = fmod(m, 5.0) < 0.5 ? 1.0 : 0.0;
    float end = major > 0.0 ? 323.0 : five > 0.0 ? 314.0 : 310.0;
    float along = saturate((r - 305.0) * unit + 0.5) * saturate((end - r) * unit + 0.5);
    sum += Hair(r * sin(a - n * Tau / 180.0) * unit, w) * along * (five > 0.0 ? 0.26 : 0.13);
    // Sparks on the inner ring, every third one large.
    n = round(a / Tau * 12.0);
    float2 s = Turn(q, n * Tau / 12.0) - float2(274.0, 0.0);
    float big = fmod(abs(n), 3.0) < 0.5 ? 10.0 : 4.8;
    float lit = 0.5 + 0.14 * sin(Time * 0.8 + n * 1.7);
    sum = lerp(sum, lit, saturate(0.5 - Star(s, big) * unit * 0.6));
    return sum;
}

float Polygon(float2 p, float n, float r)
{
    float s = Tau / n, a = atan2(p.y, p.x);
    a -= s * (floor(a / s) + 0.5);
    return length(p) * cos(a) - r;
}

// The flower of life: circles of one radius on a triangular lattice.
float Flower(float2 p, float unit, float w)
{
    const float r = 78.0;
    float2 q = Turn(p, Time * 0.012);
    float2 a = float2(r, 0), b = float2(r * 0.5, r * 0.8660254);
    float2 f = floor(float2(q.x - q.y * 0.57735027, q.y * 1.15470054) / r + 0.5);
    float web = 0.0;
    [unroll] for (int i = -2; i <= 2; i++)
        [unroll] for (int j = -2; j <= 2; j++)
            if (abs(i + j) <= 2)
                web = max(web, Hair((length(q - a * (f.x + i) - b * (f.y + j)) - r) * unit, w));
    float len = length(p);
    // A slow sweep of light around the centre.
    float sweep = 0.5 + 0.5 * cos(atan2(q.y, q.x) - Time * 0.16);
    float sum = web * saturate((292.0 - len) * 0.12) * (0.09 + 0.24 * sweep * sweep * sweep);
    sum += (Hair((len - 296.0) * unit, w) + Hair((len - 312.0) * unit, w) * 0.6) * 0.17;
    q = Turn(p, -Time * 0.016);
    sum += (Hair(Polygon(q, 6.0, 372.0) * unit, w) + Hair(Polygon(Turn(q, Tau / 12.0), 6.0, 372.0) * unit, w)) * 0.1;
    sum += Hair(Polygon(Turn(p, Time * 0.008), 12.0, 500.0) * unit, w) * 0.07;
    return sum;
}


// The background where the page shows its bare ground, `colour` elsewhere.
float3 Behind(float2 px, float3 page)
{
    float3 d = abs(page - Ground);
    // Steep: quiet fields and cards are only a few steps off the ground.
    float bare = saturate(1.0 - max(d.x, max(d.y, d.z)) * 50.0) * Fade;
    [branch] if (Backdrop != 0 && bare > 0.0)
    {
        float2 Size = Area.zw - Area.xy, at = px - Area.xy;
        float2 dip = at / Dpi;
        float unit = min(Size.x, Size.y) / 810.0;
        float2 p = (at - Size * 0.5) / unit;
        float w = 0.95 * Dpi;
        float near = length(at - Pointer) / Dpi;
        float torch = Light * exp(-near * near / 26000.0);
        float3 colour = Ground;
        if (Backdrop == 3)
        {
            float2 cell = floor(dip / 22.0);
            float2 c = (cell + 0.5) * 22.0;
            float swell = 0.5 + 0.5 * sin(c.x * 0.011 + c.y * 0.017 - Time * 0.5) * sin(c.x * 0.006 - c.y * 0.009 + Time * 0.23);
            float lit = Light * saturate(1.15 - length(c - Pointer / Dpi) / 150.0);
            float dotted = saturate(0.5 - (length(dip - c) - 1.0 - 1.5 * lit) * Dpi);
            float3 ink = Hash(cell) > 0.8 ? Spark : Ink;
            float3 grey = lerp(Ground, dot(Ground, 1.0) > 1.5 ? 0.0 : 1.0, 0.17 + 0.15 * swell);
            colour = lerp(Ground, lerp(grey, ink, saturate(lit * 1.4)), dotted * Strength);
        }
        else
        {
            float glow = saturate(1.0 - length(p) / 535.0);
            colour = lerp(colour, Ink, glow * glow * (3.0 - 2.0 * glow) * 0.075 * Strength);
            float sum = Dust(dip, Time) + (Backdrop == 1 ? Orbit(at, p, unit, w) : Flower(p, unit, w));
            colour = lerp(colour, lerp(Ink, Spark, torch * 0.6), saturate(sum * Strength * (1.0 + 1.7 * torch)));
        }
        // Noise finer than a colour step keeps the glow free of rings.
        colour += (Hash(at + frac(Time) * 61.0) - 0.5) / 255.0;
        page = lerp(page, saturate(colour), bare);
    }
    return page;
}

float RoundBox(float2 p, float2 half_, float r)
{
    float2 q = abs(p) - half_ + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

float2 Erf(float2 x)
{
    float2 s = sign(x), a = abs(x);
    x = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    x *= x;
    return s - s / (x * x);
}

// A gaussian over a rounded box: exact along x, summed along y.
float Shadow(float2 p, float2 half_, float r, float sigma)
{
    float low = p.y - half_.y, high = p.y + half_.y;
    float from = clamp(-3.0 * sigma, low, high), to = clamp(3.0 * sigma, low, high);
    float by = (to - from) / 6.0, y = from + by * 0.5, sum = 0.0;
    [unroll] for (int i = 0; i < 6; i++)
    {
        float over = min(half_.y - r - abs(p.y - y), 0.0);
        float x = half_.x - r + sqrt(max(0.0, r * r - over * over));
        float2 e = 0.5 + 0.5 * Erf((p.x + float2(-x, x)) * (0.70710678 / sigma));
        sum += (e.y - e.x) * exp(-y * y / (2.0 * sigma * sigma)) * 0.39894228 / sigma * by;
        y += by;
    }
    return sum;
}

// A letter's coverage gains contrast when the text is dark, then is corrected
// for a display gamma of 1.8: the same as gfx/host_text.rs.
float Weigh(float a, float light)
{
    float f = floor(light * 7.0 + 0.5) / 7.0, k = saturate(3.0 - 4.0 * f);
    a = a * (k + 1.0) / (a * k + 1.0);
    return saturate(a + a * (1.0 - a) * ((0.149218 * f - 0.898103) * a + (1.487498 * f - 0.325942)));
}

// Premultiplied.
float4 PS(Pixel q) : SV_Target
{
    float2 at = q.at.xy;
    uint kind = q.kind.x;
    [branch] if (kind >= 16)
    {
        // The page: `p.xy` is the texel the quad's corner shows, `p.z` its opacity.
        int2 t = int2(at - q.rect.xy + q.p.xy);
        float4 c;
        if (kind == 16) c = float4(Behind(at, Tiles.Load(int4(t, q.kind.y, 0)).rgb), 1);
        else if (kind == 17) c = Tiles.Load(int4(t, q.kind.y, 0));
        else if (kind == 18) c = float4(Behind(at, q.color.rgb), 1);
        else if (kind == 19) c = q.color; // premultiplied
        else if (kind == 20) c = float4(Behind(at, Painted.Load(int3(t, 0)).rgb), 1);
        else if (kind == 21) c = float4(Old.Load(int3(at, 0)).rgb, 1);
        else if (kind == 22)
        {
            int r = int(Blur), y = int(at.y), top = int(Area.y), end = int(Area.w) - 1;
            float3 sum = 0;
            [loop] for (int i = -r; i <= r; i++)
                sum += Page.Load(int3(at.x, clamp(y + i, top, end), 0)).rgb;
            c = float4(sum / (2 * r + 1), 1);
        }
        else
        {
            // A moving layer: the pixel's centre taken back to where it rests.
            float2 g = at - q.p.zw;
            float2 r = float2(q.shape.x * g.x + q.shape.z * g.y + q.p.x, q.shape.y * g.x + q.shape.w * g.y + q.p.y) - q.clip.xy - 0.5;
            float2 f = floor(r), k = r - f;
            int2 i = int2(f) - int2(q.clip.zw);
            if (any(i < 0) || any(i >= 254)) discard;
            c = lerp(lerp(Tiles.Load(int4(i, q.kind.y, 0)), Tiles.Load(int4(i + int2(1, 0), q.kind.y, 0)), k.x),
                     lerp(Tiles.Load(int4(i + int2(0, 1), q.kind.y, 0)), Tiles.Load(int4(i + int2(1, 1), q.kind.y, 0)), k.x), k.y);
            return c * q.other.a;
        }
        return c * q.other.a;
    }
    if (any(at < q.clip.xy) || any(at >= q.clip.zw))
        discard;
    float a = 0.0;
    float2 half_ = q.shape.zw * 0.5, p = at - q.shape.xy - half_;
    float4 colour = q.color;
    [branch] if (kind == 0)
    {
        float2 edge = saturate(min(q.shape.xy + q.shape.zw, floor(at) + 1.0) - max(q.shape.xy, floor(at)));
        a = edge.x * edge.y;
    }
    else if (kind == 1)
        a = saturate(0.5 - RoundBox(p, half_, q.p.x));
    else if (kind == 2)
        a = saturate(0.5 - RoundBox(p, half_, q.p.x)) - saturate(0.5 - RoundBox(p, half_ - q.p.y, max(q.p.x - q.p.y, 0.0)));
    else if (kind == 3)
        a = Shadow(p, half_, q.p.x, q.p.y);
    else if (kind == 4)
    {
        // A ring: `p` is its radius, half its width and the part done.
        a = saturate(0.5 + q.p.y - abs(length(p) - q.p.x));
        colour = frac(atan2(p.x, -p.y) / Tau + 1.0) < q.p.z ? q.color : q.other;
    }
    else if (kind == 5)
    {
        a = Glyphs.Load(int3(int2(at - q.rect.xy + q.p.xy), 0));
        if (q.p.z > 0.0)
            a = Weigh(a, dot(colour.rgb, float3(0.30, 0.59, 0.11)));
    }
    else
        return Sprites.Load(int3(int2(at - q.rect.xy + q.p.xy), 0)) * colour.a;
    a *= colour.a;
    return float4(colour.rgb * a, a);
}
