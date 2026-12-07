#!/usr/bin/env python3
"""Phase 0 checks behind the fibre model of `docs/engine/hair-shading.md` (PRD hair-shading, #7774).
Offline: no engine, no game data. Needs numpy.

    python3 scripts/hair-fibre-check.py          # about two minutes

1. White furnace. Integrates the model's R, TT and TRT lobes (B. Karis, "Physically Based Hair Shading in
   Unreal", SIGGRAPH 2016, slides 18-32 and 43) and the scattering term over all incident directions, for
   a uniform unit environment. A value above 1 creates energy (HAIR-BSDF-005). The Rust mirror test of
   Phase 3 replaces this.
2. Colour mapping. Single-fibre transmission at normal incidence from Chiang et al. 2016 Eq. 9 against the
   absorption Karis uses.
"""

import math

import numpy as np

IOR = 1.55  # Karis, slide 26
F0 = ((1 - IOR) / (1 + IOR)) ** 2
SHIFT = math.radians(7.5)  # middle of Marschner et al. 2003 Table 1, alpha_R -10 to -5 degrees
SCATTER_SHARE = 0.5  # share of TT's energy that returns as scattering: an engine choice
SCATTER_ALBEDO = 0.87  # TT's energy at white is about 0.88 * sqrt(C); engine choice just under it
NORMALISATION = 0.99  # takes back the excess of the published curve fits


def fresnel(x):
    return F0 + (1 - F0) * (1 - np.clip(x, 0, 1)) ** 5


def lobes(colour, roughness, view, n=800, m=720):
    """(R, TT, TRT) energy for a view at longitudinal angle `view` (radians)."""
    sin_i = ((np.arange(n) + 0.5) / n) * 2 - 1  # uniform in solid angle
    phi = ((np.arange(m) + 0.5) / m) * 2 * np.pi - np.pi
    sin_i, phi = np.meshgrid(sin_i, phi, indexing="ij")
    solid_angle = (2 / n) * (2 * np.pi / m)
    sin_r = math.sin(view)
    cos_d = np.cos((view - np.arcsin(sin_i)) / 2)
    cos_phi = np.cos(phi)
    cos_half_phi = np.abs(np.cos(phi / 2))
    wi_wr = np.sqrt(1 - sin_i * sin_i) * math.cos(view) * cos_phi + sin_i * sin_r

    def longitudinal(beta, alpha):
        return np.exp(-(sin_i + sin_r - alpha) ** 2 / (2 * beta * beta)) / (beta * math.sqrt(2 * math.pi))

    r2 = roughness * roughness
    r = longitudinal(r2, -2 * SHIFT) * 0.25 * cos_half_phi * fresnel(np.sqrt(np.clip(0.5 + 0.5 * wi_wr, 0, 1)))

    a = 1 / (1.19 / cos_d + 0.36 * cos_d)
    h = (1 + a * (0.6 - 0.8 * cos_phi)) * cos_half_phi
    f = fresnel(cos_d * np.sqrt(np.clip(1 - h * h, 0, 1)))
    through = colour ** (np.sqrt(np.clip(1 - h * h * a * a, 0, 1)) / (2 * cos_d))
    tt = longitudinal(0.5 * r2, SHIFT) * (1 - f) ** 2 * through * np.exp(-3.65 * cos_phi - 3.98)

    f = fresnel(0.5 * cos_d)
    trt = (longitudinal(2 * r2, 4 * SHIFT) * (1 - f) ** 2 * f * colour ** (0.8 / cos_d)
           * np.exp(17 * cos_phi - 16.78))
    return tuple(float(lobe.sum() * solid_angle) for lobe in (r, tt, trt))


def furnace():
    worst = {"lobes alone": (0.0, None), "lobes + scattering as published": (0.0, None),
             "this model": (0.0, None)}
    for roughness in (0.1, 0.2, 0.35, 0.5, 0.65, 0.8, 1.0):
        for colour in (1e-4, 0.03, 0.1, 0.3, 0.6, 0.9, 1.0):
            for degrees in (-80, -60, -30, 0, 30, 60, 80, 88):
                r, tt, trt = lobes(colour, roughness, math.radians(degrees))
                # The wrapped scattering term (slide 39) integrates to its albedo over the sphere.
                totals = {
                    "lobes alone": r + tt + trt,
                    "lobes + scattering as published": r + tt + trt + math.sqrt(colour),
                    "this model": NORMALISATION * (r + trt + (1 - SCATTER_SHARE) * tt
                                                   + SCATTER_SHARE * SCATTER_ALBEDO * math.sqrt(colour)),
                }
                for name, total in totals.items():
                    if total > worst[name][0]:
                        worst[name] = (total, (roughness, colour, degrees))
    print("white furnace, largest value over roughness, colour and view angle:")
    for name, (total, where) in worst.items():
        print(f"  {name:34} {total:.4f}  at roughness {where[0]}, colour {where[1]}, view {where[2]} deg")


def colour_mapping():
    beta_n = 0.3
    denominator = (5.969 - 0.215 * beta_n + 2.532 * beta_n ** 2 - 10.73 * beta_n ** 3
                   + 5.574 * beta_n ** 4 + 0.245 * beta_n ** 5)
    print("\nsingle-fibre transmission at normal incidence (Chiang azimuthal roughness 0.3):")
    print("  colour   Eq. 9, path 2   Eq. 9, path 4   Karis TT   Karis TRT")
    for colour in (0.03, 0.1, 0.3, 0.6):
        sigma = (math.log(colour) / denominator) ** 2
        # Chiang does not restate the path length it fits against, so both readings are shown.
        print(f"  {colour:<7}  {math.exp(-2 * sigma):>8.2f}        {math.exp(-4 * sigma):>8.2f}      "
              f"{colour ** 0.5:>7.2f}    {colour ** 0.8:>7.2f}")


if __name__ == "__main__":
    furnace()
    colour_mapping()
