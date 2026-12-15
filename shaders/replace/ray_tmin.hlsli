#ifndef LARP_RAY_TMIN_INCLUDED
#define LARP_RAY_TMIN_INCLUDED

// RQ_TMIN(t): a ray query's t min read from the title's data, for its check and TraceRayInline. D3D12 leaves a
// negative t min undefined. A negative t min and -0 become +0; NaN is kept, so the checks after it still leave the
// ray out. The translator clamps the same way since amd-4.7.4 (`clamp_tmin`, crates/larp-shader/src/emit/rayquery.rs);
// this does it for the replacements, which take the translator's place. From LarpCity PR 4871
// (montesbelosent-cloud); the translator's side is LarpCity PR 3586.
#define RQ_TMIN(t) ((((t) > 0.0f) || isnan(t)) ? (t) : 0.0f)

#endif
