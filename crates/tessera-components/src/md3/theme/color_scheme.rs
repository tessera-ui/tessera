//! Material 3 Spec2025 Tonal Spot color scheme generation.
//!
//! Pure-Rust implementation of the HCT color space, CAM16 appearance model,
//! HCT gamut solver, WCAG contrast helpers, and Spec2025 `TonalSpot` (phone,
//! contrast level 0.0) role mappings.

use std::f64::consts::PI;

use tessera_ui::Color;

use super::{MaterialColorScheme, argb_to_color, color_to_argb};

const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.412_338_95, 0.357_620_64, 0.180_510_42],
    [0.2126, 0.7152, 0.0722],
    [0.019_321_41, 0.119_163_82, 0.950_344_78],
];

const WHITE_POINT_D65: [f64; 3] = [95.047, 100.0, 108.883];

const XYZ_TO_CAM16RGB: [[f64; 3]; 3] = [
    [0.401_288, 0.650_173, -0.051_461],
    [-0.250_268, 1.204_414, 0.045_854],
    [-0.002_079, 0.048_952, 0.953_127],
];

const SCALED_DISCOUNT_FROM_LINRGB: [[f64; 3]; 3] = [
    [
        0.001_200_833_568_784_504,
        0.002_389_694_492_170_889,
        0.000_279_574_288_586_112_4,
    ],
    [
        0.000_589_108_665_137_599_9,
        0.002_978_550_257_343_876,
        0.000_327_066_610_400_839_8,
    ],
    [
        0.000_101_466_924_916_405_72,
        0.000_536_421_435_918_669_4,
        0.003_297_940_177_071_207_6,
    ],
];

const LINRGB_FROM_SCALED_DISCOUNT: [[f64; 3]; 3] = [
    [
        1_373.219_870_959_423_1,
        -1_100.425_119_075_482_1,
        -7.278_681_089_101_213,
    ],
    [
        -271.815_969_077_903,
        559.658_046_594_073_3,
        -32.460_474_827_911_94,
    ],
    [
        1.962_289_959_966_566_6,
        -57.173_814_538_844_006,
        308.723_319_781_238_5,
    ],
];

const Y_FROM_LINRGB: [f64; 3] = [0.2126, 0.7152, 0.0722];

const CRITICAL_PLANES: [f64; 255] = [
    0.015_176_349_177_441_876,
    0.045_529_047_532_325_624,
    0.075_881_745_887_209_38,
    0.106_234_444_242_093_13,
    0.136_587_142_596_976_85,
    0.166_939_840_951_860_62,
    0.197_292_539_306_744_34,
    0.227_645_237_661_628_1,
    0.257_997_936_016_511_9,
    0.288_350_634_371_395_63,
    0.318_830_090_443_053_2,
    0.350_925_934_958_123,
    0.384_831_493_309_642_6,
    0.420_574_803_010_494_66,
    0.458_183_274_052_838,
    0.497_683_725_027_402_3,
    0.539_102_415_980_638_1,
    0.582_465_078_404_089_8,
    0.627_796_942_691_410_7,
    0.675_122_763_349_862_3,
    0.724_466_842_212_892_1,
    0.775_853_049_866_786,
    0.829_304_845_476_233,
    0.884_845_295_169_849_8,
    0.942_497_089_126_609,
    1.002_282_557_486_904,
    1.064_223_685_197_357_7,
    1.128_342_125_885_829_7,
    1.194_659_214_852_212_8,
    1.263_195_981_251_186_4,
    1.333_973_159_534_903_4,
    1.407_011_200_216_447,
    1.482_330_280_008_641_5,
    1.559_950_311_387_327_2,
    1.639_890_951_623_367_7,
    1.722_171_611_323_410_5,
    1.806_811_462_515_637_7,
    1.893_829_446_313_407_3,
    1.983_244_280_186_685_2,
    2.075_074_464_868_551,
    2.169_338_290_921_623_4,
    2.266_053_844_987_206_3,
    2.365_239_015_737_95,
    2.466_911_499_553_200_7,
    2.571_088_805_934_576_4,
    2.677_788_262_677_978_5,
    2.787_027_020_816_925_7,
    2.898_822_059_350_997,
    3.013_190_189_772_090_7,
    3.130_148_060_400_286_3,
    3.249_712_160_540_222_6,
    3.371_898_824_468_108_7,
    3.496_724_235_258_794_6,
    3.624_204_428_461_639,
    3.754_355_295_633_311,
    3.887_192_587_735_158,
    4.022_731_918_402_185,
    4.160_988_767_090_289,
    4.301_978_482_107_941,
    4.445_716_283_538_092,
    4.592_217_266_055_746,
    4.741_496_401_646_282,
    4.893_568_542_229_298,
    5.048_448_422_192_488,
    5.206_150_660_839_72,
    5.366_689_764_757_337_5,
    5.530_080_130_102_386_5,
    5.696_336_044_816_294,
    5.865_471_690_767_354,
    6.037_501_145_825_082,
    6.212_438_385_869_475,
    6.390_297_286_737_924,
    6.571_091_626_112_461,
    6.754_835_085_349_804_5,
    6.941_541_251_256_611,
    7.131_223_617_812_143,
    7.323_895_587_840_543,
    7.519_570_474_634_666_5,
    7.718_261_503_533_434_5,
    7.919_981_813_454_504,
    8.124_744_458_384_042,
    8.332_562_408_825_165,
    8.543_448_553_206_703,
    8.757_415_699_253_682,
    8.974_476_575_321_063,
    9.194_643_831_691_977,
    9.417_930_041_841_84,
    9.644_347_703_669_503,
    9.873_909_240_696_694,
    10.106_627_003_236_781,
    10.342_513_269_534_024,
    10.581_580_246_874_27,
    10.823_840_072_668_1,
    11.069_304_815_507_364,
    11.317_986_476_196_008,
    11.569_896_988_756_01,
    11.825_048_221_409_341,
    12.083_451_977_536_606,
    12.345_119_996_613_247,
    12.610_063_955_123_938,
    12.878_295_467_455_942,
    13.149_826_086_772_048,
    13.424_667_305_863_72,
    13.702_830_557_985_108,
    13.984_327_217_668_513,
    14.269_168_601_521_828,
    14.557_365_969_008_56,
    14.848_930_523_210_871,
    15.143_873_411_576_273,
    15.442_205_726_648_32,
    15.743_938_506_781_891,
    16.049_082_736_843_37,
    16.357_649_348_896_34,
    16.669_649_222_873_04,
    16.985_093_187_232_053,
    17.303_992_019_602_69,
    17.626_356_447_416_25,
    17.952_197_148_524_76,
    18.281_524_751_807_332,
    18.614_349_837_764_564,
    18.950_682_939_101_38,
    19.290_534_541_298_456,
    19.633_915_083_172_692,
    19.980_834_957_426_89,
    20.331_304_511_189_067,
    20.685_334_046_541_502,
    21.042_933_821_039_977,
    21.404_114_048_223_256,
    21.768_884_898_113_22,
    22.137_256_497_705_877,
    22.509_238_931_453_28,
    22.884_842_241_736_916,
    23.264_076_429_332_462,
    23.646_951_453_866_3,
    24.033_477_234_264_016,
    24.423_663_649_190_83,
    24.817_520_537_484_558,
    25.215_057_698_580_89,
    25.616_284_892_931_38,
    26.021_211_842_414_342,
    26.429_848_230_738_664,
    26.842_203_703_840_827,
    27.258_287_870_275_353,
    27.678_110_301_598_522,
    28.101_680_532_745_97,
    28.529_008_062_403_893,
    28.960_102_353_374_22,
    29.394_972_832_933_96,
    29.833_628_893_188_45,
    30.276_079_891_419_332,
    30.722_335_150_426_627,
    31.172_403_958_865_512,
    31.626_295_571_577_85,
    32.084_019_209_918_37,
    32.545_584_062_075_92,
    33.010_999_283_389_665,
    33.480_273_996_660_3,
    33.953_417_292_456_834,
    34.430_438_229_418_264,
    34.911_345_834_551_085,
    35.396_149_103_522_07,
    35.884_857_000_946_71,
    36.377_478_460_673_49,
    36.874_022_386_063_82,
    37.374_497_650_267_89,
    37.878_913_096_496_59,
    38.387_277_538_289_26,
    38.899_599_759_777_85,
    39.415_888_515_946_97,
    39.936_152_532_890_54,
    40.460_400_508_064_545,
    40.988_641_110_536_29,
    41.520_882_981_230_194,
    42.057_134_733_170_16,
    42.597_404_951_718_396,
    43.141_702_194_811_224,
    43.690_034_993_191_3,
    44.242_411_850_636_97,
    44.798_841_244_188_324,
    45.359_331_624_370_17,
    45.923_891_415_412_09,
    46.492_529_015_465_52,
    47.065_252_796_817_916,
    47.642_071_106_104_09,
    48.222_992_264_514_68,
    48.808_024_568_002_054,
    49.397_176_287_483_3,
    49.990_455_669_040_8,
    50.587_870_934_119_984,
    51.189_430_279_724_725,
    51.795_141_878_610_14,
    52.405_013_879_472_88,
    53.019_054_407_139_2,
    53.637_271_562_750_364,
    54.259_673_423_945_976,
    54.886_268_045_044_93,
    55.517_063_457_223_934,
    56.152_067_668_694_24,
    56.791_288_664_875_74,
    57.434_734_408_569_16,
    58.082_412_840_126_21,
    58.734_331_877_617_365,
    59.390_499_416_998_07,
    60.050_923_332_272_51,
    60.715_611_475_655_585,
    61.384_571_677_733_11,
    62.057_811_747_619_894,
    62.735_339_473_115_9,
    63.417_162_620_860_914,
    64.103_288_936_486_92,
    64.793_726_144_769_21,
    65.488_481_949_775_29,
    66.187_564_035_012_24,
    66.890_980_063_572_58,
    67.598_737_678_278_08,
    68.310_844_501_822_22,
    69.027_308_136_910_93,
    69.748_136_166_401_64,
    70.473_336_153_441_07,
    71.202_915_641_601_04,
    71.936_882_155_013_12,
    72.675_243_198_501_72,
    73.418_006_257_715_42,
    74.165_178_799_257_33,
    74.916_768_270_813_6,
    75.672_782_101_280_72,
    76.433_227_700_891_46,
    77.198_112_461_339_3,
    77.967_443_755_901_67,
    78.741_228_939_561_74,
    79.519_475_349_129_04,
    80.302_190_303_358_69,
    81.089_381_103_069_34,
    81.881_055_031_259_99,
    82.677_219_353_225_41,
    83.477_881_316_670_6,
    84.283_048_151_823_72,
    85.092_727_071_548_08,
    85.906_925_271_453_02,
    86.725_649_930_003_43,
    87.548_908_208_628_19,
    88.376_707_251_827_7,
    89.209_054_187_280_1,
    90.045_956_125_946_55,
    90.887_420_162_175_18,
    91.733_453_373_804_38,
    92.584_062_822_264_91,
    93.439_255_552_680_66,
    94.299_038_593_969_02,
    95.163_418_958_939_69,
    96.032_403_644_392_74,
    96.905_999_631_215_9,
    97.784_213_884_480_44,
    98.667_053_353_536_6,
    99.554_524_972_107_76,
];

const CONTRAST_RATIO_EPSILON: f64 = 0.04;
const LUMINANCE_GAMUT_MAP_TOLERANCE: f64 = 0.4;

#[derive(Clone, Copy)]
struct ViewingConditions {
    aw: f64,
    nbb: f64,
    ncb: f64,
    c: f64,
    nc: f64,
    n: f64,
    rgb_d: [f64; 3],
    fl: f64,
    z: f64,
}

impl ViewingConditions {
    fn default_srgb() -> Self {
        let white_point = WHITE_POINT_D65;
        let adapting_luminance = 200.0 / PI * y_from_lstar(50.0) / 100.0;
        let background_lstar = 50.0_f64.max(0.1);
        let surround = 2.0;

        let r_w = (white_point[0] * XYZ_TO_CAM16RGB[0][0])
            + (white_point[1] * XYZ_TO_CAM16RGB[0][1])
            + (white_point[2] * XYZ_TO_CAM16RGB[0][2]);
        let g_w = (white_point[0] * XYZ_TO_CAM16RGB[1][0])
            + (white_point[1] * XYZ_TO_CAM16RGB[1][1])
            + (white_point[2] * XYZ_TO_CAM16RGB[1][2]);
        let b_w = (white_point[0] * XYZ_TO_CAM16RGB[2][0])
            + (white_point[1] * XYZ_TO_CAM16RGB[2][1])
            + (white_point[2] * XYZ_TO_CAM16RGB[2][2]);

        let f = 0.8 + (surround / 10.0);
        let c = if f >= 0.9 {
            lerp(0.59, 0.69, (f - 0.9) * 10.0)
        } else {
            lerp(0.525, 0.59, (f - 0.8) * 10.0)
        };
        let d = (f * (1.0 - ((1.0 / 3.6) * ((-adapting_luminance - 42.0) / 92.0).exp())))
            .clamp(0.0, 1.0);
        let nc = f;
        let rgb_d = [
            d * (100.0 / r_w) + 1.0 - d,
            d * (100.0 / g_w) + 1.0 - d,
            d * (100.0 / b_w) + 1.0 - d,
        ];
        let k = 1.0 / (5.0 * adapting_luminance + 1.0);
        let k4 = k * k * k * k;
        let k4_f = 1.0 - k4;
        let fl =
            (k4 * adapting_luminance) + (0.1 * k4_f * k4_f * (5.0 * adapting_luminance).cbrt());
        let n = y_from_lstar(background_lstar) / white_point[1];
        let z = 1.48 + n.sqrt();
        let nbb = 0.725 / n.powf(0.2);
        let ncb = nbb;

        let rgb_a_factors = [
            (fl * rgb_d[0] * r_w / 100.0).powf(0.42),
            (fl * rgb_d[1] * g_w / 100.0).powf(0.42),
            (fl * rgb_d[2] * b_w / 100.0).powf(0.42),
        ];
        let rgb_a = [
            (400.0 * rgb_a_factors[0]) / (rgb_a_factors[0] + 27.13),
            (400.0 * rgb_a_factors[1]) / (rgb_a_factors[1] + 27.13),
            (400.0 * rgb_a_factors[2]) / (rgb_a_factors[2] + 27.13),
        ];
        let aw = ((2.0 * rgb_a[0]) + rgb_a[1] + (0.05 * rgb_a[2])) * nbb;

        Self {
            aw,
            nbb,
            ncb,
            c,
            nc,
            n,
            rgb_d,
            fl,
            z,
        }
    }
}

#[derive(Clone, Copy)]
struct Hct {
    hue: f64,
    chroma: f64,
    argb: u32,
}

impl Hct {
    fn from_int(argb: u32) -> Self {
        let (hue, chroma) = cam16_hue_chroma(argb);
        Self { hue, chroma, argb }
    }

    fn from(hue: f64, chroma: f64, tone: f64) -> Self {
        Self::from_int(solve_to_int(hue, chroma, tone))
    }

    fn is_yellow(hue: f64) -> bool {
        (105.0..125.0).contains(&hue)
    }
}

#[derive(Clone, Copy)]
struct Palette {
    hue: f64,
    chroma: f64,
}

impl Palette {
    fn hct(self, tone: f64, chroma_multiplier: f64) -> Hct {
        Hct::from(self.hue, self.chroma * chroma_multiplier, tone)
    }

    fn argb(self, tone: f64, chroma_multiplier: f64) -> u32 {
        self.hct(tone, chroma_multiplier).argb
    }
}

#[inline]
fn lerp(start: f64, stop: f64, amount: f64) -> f64 {
    (1.0 - amount) * start + amount * stop
}

fn sanitize_degrees(mut degrees: f64) -> f64 {
    degrees %= 360.0;
    if degrees < 0.0 {
        degrees += 360.0;
    }
    degrees
}

fn matrix_multiply(row: &[f64; 3], matrix: &[[f64; 3]; 3]) -> [f64; 3] {
    [
        row[0] * matrix[0][0] + row[1] * matrix[0][1] + row[2] * matrix[0][2],
        row[0] * matrix[1][0] + row[1] * matrix[1][1] + row[2] * matrix[1][2],
        row[0] * matrix[2][0] + row[1] * matrix[2][1] + row[2] * matrix[2][2],
    ]
}

fn linearized(rgb_component: u8) -> f64 {
    let normalized = f64::from(rgb_component) / 255.0;
    if normalized <= 0.040_449_936 {
        normalized / 12.92 * 100.0
    } else {
        ((normalized + 0.055) / 1.055).powf(2.4) * 100.0
    }
}

fn delinearized(rgb_component: f64) -> u8 {
    let normalized = rgb_component / 100.0;
    let value = if normalized <= 0.003_130_8 {
        normalized * 12.92
    } else {
        1.055 * normalized.powf(1.0 / 2.4) - 0.055
    };
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

fn true_delinearized(rgb_component: f64) -> f64 {
    let normalized = rgb_component / 100.0;
    let value = if normalized <= 0.003_130_8 {
        normalized * 12.92
    } else {
        1.055 * normalized.powf(1.0 / 2.4) - 0.055
    };
    value * 255.0
}

fn argb_from_rgb(r: u8, g: u8, b: u8) -> u32 {
    0xFF00_0000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

fn argb_from_linrgb(linrgb: [f64; 3]) -> u32 {
    argb_from_rgb(
        delinearized(linrgb[0]),
        delinearized(linrgb[1]),
        delinearized(linrgb[2]),
    )
}

fn lab_f(t: f64) -> f64 {
    let e = 216.0 / 24389.0;
    let kappa = 24389.0 / 27.0;
    if t > e {
        t.powf(1.0 / 3.0)
    } else {
        (kappa * t + 16.0) / 116.0
    }
}

fn lab_inv_f(ft: f64) -> f64 {
    let e = 216.0 / 24389.0;
    let kappa = 24389.0 / 27.0;
    let ft3 = ft * ft * ft;
    if ft3 > e {
        ft3
    } else {
        (116.0 * ft - 16.0) / kappa
    }
}

fn y_from_lstar(lstar: f64) -> f64 {
    100.0 * lab_inv_f((lstar + 16.0) / 116.0)
}

fn lstar_from_y(y: f64) -> f64 {
    lab_f(y / 100.0) * 116.0 - 16.0
}

fn argb_from_lstar(lstar: f64) -> u32 {
    let component = delinearized(y_from_lstar(lstar));
    argb_from_rgb(component, component, component)
}

fn cam16_hue_chroma(argb: u32) -> (f64, f64) {
    let r_l = linearized(((argb >> 16) & 0xFF) as u8);
    let g_l = linearized(((argb >> 8) & 0xFF) as u8);
    let b_l = linearized((argb & 0xFF) as u8);
    let [x, y, z] = matrix_multiply(&[r_l, g_l, b_l], &SRGB_TO_XYZ);

    let vc = ViewingConditions::default_srgb();
    let [r_t, g_t, b_t] = matrix_multiply(&[x, y, z], &XYZ_TO_CAM16RGB);
    let r_d = vc.rgb_d[0] * r_t;
    let g_d = vc.rgb_d[1] * g_t;
    let b_d = vc.rgb_d[2] * b_t;

    let r_a_f = (vc.fl * r_d.abs() / 100.0).powf(0.42);
    let g_a_f = (vc.fl * g_d.abs() / 100.0).powf(0.42);
    let b_a_f = (vc.fl * b_d.abs() / 100.0).powf(0.42);
    let r_a = r_d.signum() * 400.0 * r_a_f / (r_a_f + 27.13);
    let g_a = g_d.signum() * 400.0 * g_a_f / (g_a_f + 27.13);
    let b_a = b_d.signum() * 400.0 * b_a_f / (b_a_f + 27.13);

    let a = (11.0 * r_a + -12.0 * g_a + b_a) / 11.0;
    let b = (r_a + g_a - 2.0 * b_a) / 9.0;
    let u = (20.0 * r_a + 20.0 * g_a + 21.0 * b_a) / 20.0;
    let p2 = (40.0 * r_a + 20.0 * g_a + b_a) / 20.0;

    let atan_degrees = f64::atan2(b, a).to_degrees();
    let hue = if atan_degrees < 0.0 {
        atan_degrees + 360.0
    } else if atan_degrees >= 360.0 {
        atan_degrees - 360.0
    } else {
        atan_degrees
    };

    let ac = p2 * vc.nbb;
    let j = 100.0 * (ac / vc.aw).powf(vc.c * vc.z);
    let hue_prime = if hue < 20.14 { hue + 360.0 } else { hue };
    let e_hue = 0.25 * ((hue_prime.to_radians() + 2.0).cos() + 3.8);
    let p1 = 50_000.0 / 13.0 * e_hue * vc.nc * vc.ncb;
    let t = p1 * f64::hypot(a, b) / (u + 0.305);
    let alpha = (1.64 - 0.29_f64.powf(vc.n)).powf(0.73) * t.powf(0.9);
    let chroma = alpha * (j / 100.0).sqrt();
    (hue, chroma)
}

fn sanitize_radians(angle: f64) -> f64 {
    (angle + PI * 8.0) % (PI * 2.0)
}

fn chromatic_adaptation(component: f64) -> f64 {
    let af = component.abs().powf(0.42);
    component.signum() * 400.0 * af / (af + 27.13)
}

fn inverse_chromatic_adaptation(adapted: f64) -> f64 {
    let adapted_abs = adapted.abs();
    let base = (27.13 * adapted_abs / (400.0 - adapted_abs)).max(0.0);
    adapted.signum() * base.powf(1.0 / 0.42)
}

fn hue_of(linrgb: [f64; 3]) -> f64 {
    let scaled_discount = matrix_multiply(&linrgb, &SCALED_DISCOUNT_FROM_LINRGB);
    let r_a = chromatic_adaptation(scaled_discount[0]);
    let g_a = chromatic_adaptation(scaled_discount[1]);
    let b_a = chromatic_adaptation(scaled_discount[2]);
    let a = (11.0 * r_a + -12.0 * g_a + b_a) / 11.0;
    let b = (r_a + g_a - 2.0 * b_a) / 9.0;
    f64::atan2(b, a)
}

fn are_in_cyclic_order(a: f64, b: f64, c: f64) -> bool {
    sanitize_radians(b - a) < sanitize_radians(c - a)
}

fn set_coordinate(source: [f64; 3], coordinate: f64, target: [f64; 3], axis: usize) -> [f64; 3] {
    let t = (coordinate - source[axis]) / (target[axis] - source[axis]);
    [
        source[0] + (target[0] - source[0]) * t,
        source[1] + (target[1] - source[1]) * t,
        source[2] + (target[2] - source[2]) * t,
    ]
}

fn is_bounded(x: f64) -> bool {
    (0.0..=100.0).contains(&x)
}

fn nth_vertex(y: f64, n: usize) -> [f64; 3] {
    let [k_r, k_g, k_b] = Y_FROM_LINRGB;
    let coord_a = if n % 4 <= 1 { 0.0 } else { 100.0 };
    let coord_b = if n.is_multiple_of(2) { 0.0 } else { 100.0 };
    if n < 4 {
        let g = coord_a;
        let b = coord_b;
        let r = (y - g * k_g - b * k_b) / k_r;
        if is_bounded(r) {
            [r, g, b]
        } else {
            [-1.0, -1.0, -1.0]
        }
    } else if n < 8 {
        let b = coord_a;
        let r = coord_b;
        let g = (y - r * k_r - b * k_b) / k_g;
        if is_bounded(g) {
            [r, g, b]
        } else {
            [-1.0, -1.0, -1.0]
        }
    } else {
        let r = coord_a;
        let g = coord_b;
        let b = (y - r * k_r - g * k_g) / k_b;
        if is_bounded(b) {
            [r, g, b]
        } else {
            [-1.0, -1.0, -1.0]
        }
    }
}

fn bisect_to_segment(y: f64, target_hue: f64) -> [[f64; 3]; 2] {
    let mut left = [-1.0, -1.0, -1.0];
    let mut right = left;
    let mut left_hue = 0.0;
    let mut right_hue = 0.0;
    let mut initialized = false;
    let mut uncut = true;
    for n in 0..12 {
        let mid = nth_vertex(y, n);
        if mid[0] < 0.0 {
            continue;
        }
        let mid_hue = hue_of(mid);
        if !initialized {
            left = mid;
            right = mid;
            left_hue = mid_hue;
            right_hue = mid_hue;
            initialized = true;
            continue;
        }
        if uncut || are_in_cyclic_order(left_hue, mid_hue, right_hue) {
            uncut = false;
            if are_in_cyclic_order(left_hue, target_hue, mid_hue) {
                right = mid;
                right_hue = mid_hue;
            } else {
                left = mid;
                left_hue = mid_hue;
            }
        }
    }
    [left, right]
}

fn critical_plane_below(x: f64) -> isize {
    (x - 0.5).floor() as isize
}

fn critical_plane_above(x: f64) -> isize {
    (x - 0.5).ceil() as isize
}

fn bisect_to_limit(y: f64, target_hue: f64) -> [f64; 3] {
    let [mut left, mut right] = bisect_to_segment(y, target_hue);
    let mut left_hue = hue_of(left);
    for axis in 0..=2 {
        if left[axis] != right[axis] {
            let (mut l_plane, mut r_plane) = if left[axis] < right[axis] {
                (
                    critical_plane_below(true_delinearized(left[axis])),
                    critical_plane_above(true_delinearized(right[axis])),
                )
            } else {
                (
                    critical_plane_above(true_delinearized(left[axis])),
                    critical_plane_below(true_delinearized(right[axis])),
                )
            };
            for _ in 0..8 {
                if (r_plane - l_plane).abs() <= 1 {
                    break;
                }
                let m_plane = ((l_plane + r_plane) as f64 / 2.0).floor() as isize;
                let mid_plane_coordinate = CRITICAL_PLANES[m_plane as usize];
                let mid = set_coordinate(left, mid_plane_coordinate, right, axis);
                let mid_hue = hue_of(mid);
                if are_in_cyclic_order(left_hue, target_hue, mid_hue) {
                    right = mid;
                    r_plane = m_plane;
                } else {
                    left = mid;
                    left_hue = mid_hue;
                    l_plane = m_plane;
                }
            }
        }
    }
    [
        (left[0] + right[0]) / 2.0,
        (left[1] + right[1]) / 2.0,
        (left[2] + right[2]) / 2.0,
    ]
}

fn find_result_by_j(hue_radians: f64, chroma: f64, y: f64) -> u32 {
    let mut j = y.sqrt() * 11.0;
    let vc = ViewingConditions::default_srgb();
    let t_inner_coeff = 1.0 / (1.64 - 0.29_f64.powf(vc.n)).powf(0.73);
    let e_hue = 0.25 * ((hue_radians + 2.0).cos() + 3.8);
    let p1 = e_hue * (50_000.0 / 13.0) * vc.nc * vc.ncb;
    let h_sin = hue_radians.sin();
    let h_cos = hue_radians.cos();

    for iteration_round in 0..5 {
        let j_normalized = j / 100.0;
        let alpha = if chroma == 0.0 || j == 0.0 {
            0.0
        } else {
            chroma / j_normalized.sqrt()
        };
        let t = (alpha * t_inner_coeff).powf(1.0 / 0.9);
        let ac = vc.aw * j_normalized.powf(1.0 / vc.c / vc.z);
        let p2 = ac / vc.nbb;
        let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * p1 + 11.0 * t * h_cos + 108.0 * t * h_sin);
        let a = gamma * h_cos;
        let b = gamma * h_sin;
        let r_a = (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0;
        let g_a = (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0;
        let b_a = (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0;
        let r_c_scaled = inverse_chromatic_adaptation(r_a);
        let g_c_scaled = inverse_chromatic_adaptation(g_a);
        let b_c_scaled = inverse_chromatic_adaptation(b_a);
        let linrgb = matrix_multiply(
            &[r_c_scaled, g_c_scaled, b_c_scaled],
            &LINRGB_FROM_SCALED_DISCOUNT,
        );
        if linrgb[0] < 0.0 || linrgb[1] < 0.0 || linrgb[2] < 0.0 {
            return 0;
        }
        let fnj = Y_FROM_LINRGB[0] * linrgb[0]
            + Y_FROM_LINRGB[1] * linrgb[1]
            + Y_FROM_LINRGB[2] * linrgb[2];
        if fnj <= 0.0 {
            return 0;
        }
        if iteration_round == 4 || (fnj - y).abs() < 0.002 {
            if linrgb[0] > 100.01 || linrgb[1] > 100.01 || linrgb[2] > 100.01 {
                return 0;
            }
            return argb_from_linrgb(linrgb);
        }
        j -= (fnj - y) * j / (2.0 * fnj);
    }
    0
}

fn solve_to_int(hue_degrees: f64, chroma: f64, lstar: f64) -> u32 {
    if chroma < 0.0001 || !(0.0001..=99.9999).contains(&lstar) {
        return argb_from_lstar(lstar);
    }
    let hue_radians = sanitize_degrees(hue_degrees) / 180.0 * PI;
    let y = y_from_lstar(lstar);
    let exact_answer = find_result_by_j(hue_radians, chroma, y);
    if exact_answer != 0 {
        return exact_answer;
    }
    argb_from_linrgb(bisect_to_limit(y, hue_radians))
}

fn ratio_of_ys(y1: f64, y2: f64) -> f64 {
    let lighter = f64::max(y1, y2);
    let darker = if lighter == y2 { y1 } else { y2 };
    (lighter + 5.0) / (darker + 5.0)
}

fn ratio_of_tones(t1: f64, t2: f64) -> f64 {
    ratio_of_ys(
        y_from_lstar(t1.clamp(0.0, 100.0)),
        y_from_lstar(t2.clamp(0.0, 100.0)),
    )
}

fn lighter(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) {
        return -1.0;
    }
    let dark_y = y_from_lstar(tone);
    let light_y = ratio * (dark_y + 5.0) - 5.0;
    if !(0.0..=100.0).contains(&light_y) {
        return -1.0;
    }
    let real_contrast = ratio_of_ys(light_y, dark_y);
    if real_contrast < ratio && (real_contrast - ratio).abs() > CONTRAST_RATIO_EPSILON {
        return -1.0;
    }
    let return_value = lstar_from_y(light_y) + LUMINANCE_GAMUT_MAP_TOLERANCE;
    if !(0.0..=100.0).contains(&return_value) {
        return -1.0;
    }
    return_value
}

fn lighter_unsafe(tone: f64, ratio: f64) -> f64 {
    let safe = lighter(tone, ratio);
    if safe < 0.0 { 100.0 } else { safe }
}

fn darker(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) {
        return -1.0;
    }
    let light_y = y_from_lstar(tone);
    let dark_y = ((light_y + 5.0) / ratio) - 5.0;
    if !(0.0..=100.0).contains(&dark_y) {
        return -1.0;
    }
    let real_contrast = ratio_of_ys(light_y, dark_y);
    if real_contrast < ratio && (real_contrast - ratio).abs() > CONTRAST_RATIO_EPSILON {
        return -1.0;
    }
    let return_value = lstar_from_y(dark_y) - LUMINANCE_GAMUT_MAP_TOLERANCE;
    if !(0.0..=100.0).contains(&return_value) {
        return -1.0;
    }
    return_value
}

fn darker_unsafe(tone: f64, ratio: f64) -> f64 {
    darker(tone, ratio).max(0.0)
}

fn foreground_tone(bg_tone: f64, ratio: f64) -> f64 {
    let lighter_tone = lighter_unsafe(bg_tone, ratio);
    let darker_tone = darker_unsafe(bg_tone, ratio);
    let lighter_ratio = ratio_of_tones(lighter_tone, bg_tone);
    let darker_ratio = ratio_of_tones(darker_tone, bg_tone);
    if bg_tone.round() < 60.0 {
        let negligible = (lighter_ratio - darker_ratio).abs() < 0.1
            && lighter_ratio < ratio
            && darker_ratio < ratio;
        if lighter_ratio >= ratio || lighter_ratio >= darker_ratio || negligible {
            lighter_tone
        } else {
            darker_tone
        }
    } else if darker_ratio >= ratio || darker_ratio >= lighter_ratio {
        darker_tone
    } else {
        lighter_tone
    }
}

fn piecewise_value(source_hue: f64, breakpoints: &[f64], values: &[f64]) -> f64 {
    let size = breakpoints.len().saturating_sub(1).min(values.len());
    for i in 0..size {
        if source_hue >= breakpoints[i] && source_hue < breakpoints[i + 1] {
            return sanitize_degrees(values[i]);
        }
    }
    source_hue
}

fn rotated_hue(source_hue: f64, breakpoints: &[f64], rotations: &[f64]) -> f64 {
    let size = breakpoints.len().saturating_sub(1).min(rotations.len());
    let rotation = if size == 0 {
        0.0
    } else {
        piecewise_value(source_hue, breakpoints, rotations)
    };
    sanitize_degrees(source_hue + rotation)
}

fn find_best_tone_for_chroma(
    hue: f64,
    chroma: f64,
    mut tone: f64,
    by_decreasing_tone: bool,
) -> f64 {
    let mut answer = tone;
    let mut best_candidate = Hct::from(hue, chroma, answer);
    while best_candidate.chroma < chroma {
        if !(0.0..=100.0).contains(&tone) {
            break;
        }
        tone += if by_decreasing_tone { -1.0 } else { 1.0 };
        let new_candidate = Hct::from(hue, chroma, tone);
        if best_candidate.chroma < new_candidate.chroma {
            best_candidate = new_candidate;
            answer = tone;
        }
    }
    answer
}

fn t_max_c_clamped(palette: Palette, lower: f64, upper: f64) -> f64 {
    find_best_tone_for_chroma(palette.hue, palette.chroma, 100.0, true).clamp(lower, upper)
}

fn t_max_c(palette: Palette) -> f64 {
    t_max_c_clamped(palette, 0.0, 100.0)
}

fn t_min_c_clamped(palette: Palette, lower: f64, upper: f64) -> f64 {
    find_best_tone_for_chroma(palette.hue, palette.chroma, 0.0, false).clamp(lower, upper)
}

fn clamp_bg_tone(tone: f64) -> f64 {
    if tone >= 57.0 {
        tone.clamp(65.0, 100.0)
    } else {
        tone.clamp(0.0, 49.0)
    }
}

fn resolve_accent_tone(self_tone: f64, container_tone: f64, bg_tone: f64, is_dark: bool) -> f64 {
    let mut tone = if is_dark {
        self_tone.clamp(container_tone + 5.0, 100.0)
    } else {
        self_tone.clamp(0.0, container_tone - 5.0)
    };
    if ratio_of_tones(bg_tone, tone) < 4.5 {
        tone = foreground_tone(bg_tone, 4.5);
    }
    clamp_bg_tone(tone)
}

pub(super) fn scheme_from_seed(seed: Color, is_dark: bool) -> MaterialColorScheme {
    let source_hct = Hct::from_int(color_to_argb(seed));
    let source_hue = source_hct.hue;

    let primary_palette = Palette {
        hue: source_hue,
        chroma: if is_dark { 26.0 } else { 32.0 },
    };
    let secondary_palette = Palette {
        hue: source_hue,
        chroma: 16.0,
    };
    let tertiary_palette = Palette {
        hue: rotated_hue(
            source_hue,
            &[0.0, 20.0, 71.0, 161.0, 333.0, 360.0],
            &[-40.0, 48.0, -32.0, 40.0, -32.0],
        ),
        chroma: 28.0,
    };
    let neutral_palette = Palette {
        hue: source_hue,
        chroma: 5.0,
    };
    let error_palette = Palette {
        hue: piecewise_value(
            source_hue,
            &[0.0, 3.0, 13.0, 23.0, 33.0, 43.0, 153.0, 273.0, 360.0],
            &[12.0, 22.0, 32.0, 12.0, 22.0, 32.0, 22.0, 12.0],
        ),
        chroma: 60.0,
    };

    let neutral_is_yellow = Hct::is_yellow(neutral_palette.hue);
    let surface_tone = if is_dark {
        4.0
    } else if neutral_is_yellow {
        99.0
    } else {
        98.0
    };
    let surface_dim_tone = if is_dark {
        4.0
    } else if neutral_is_yellow {
        90.0
    } else {
        87.0
    };
    let surface_bright_tone = if is_dark {
        18.0
    } else if neutral_is_yellow {
        99.0
    } else {
        98.0
    };
    let surface_dim_bright_chroma = if is_dark { 1.0 } else { 1.7 };
    let surface_container_lowest_tone = if is_dark { 0.0 } else { 100.0 };
    let surface_container_low_tone = if is_dark {
        6.0
    } else if neutral_is_yellow {
        98.0
    } else {
        96.0
    };
    let surface_container_tone = if is_dark {
        9.0
    } else if neutral_is_yellow {
        96.0
    } else {
        94.0
    };
    let surface_container_high_tone = if is_dark {
        12.0
    } else if neutral_is_yellow {
        94.0
    } else {
        92.0
    };
    let surface_container_highest_tone = if is_dark {
        15.0
    } else if neutral_is_yellow {
        92.0
    } else {
        90.0
    };

    let ref_bg_tone = if is_dark {
        surface_bright_tone
    } else {
        surface_dim_tone
    };
    let inverse_surface_tone = if is_dark { 98.0 } else { 4.0 };

    let on_surface_tone = foreground_tone(ref_bg_tone, if is_dark { 11.0 } else { 9.0 });
    let on_surface_variant_tone = foreground_tone(ref_bg_tone, if is_dark { 6.0 } else { 4.5 });
    let outline_tone = foreground_tone(ref_bg_tone, 3.0);
    let outline_variant_tone = foreground_tone(ref_bg_tone, 1.5);
    let inverse_on_surface_tone = foreground_tone(inverse_surface_tone, 7.0);

    let primary_container_tone = if is_dark {
        t_min_c_clamped(primary_palette, 35.0, 93.0)
    } else {
        t_max_c_clamped(primary_palette, 0.0, 90.0)
    };
    let primary_tone = resolve_accent_tone(
        if is_dark {
            80.0
        } else {
            t_max_c(primary_palette)
        },
        primary_container_tone,
        ref_bg_tone,
        is_dark,
    );
    let on_primary_tone = foreground_tone(primary_tone, 6.0);
    let on_primary_container_tone = foreground_tone(primary_container_tone, 6.0);
    let inverse_primary_init = t_max_c(primary_palette);
    let inverse_primary_tone = if ratio_of_tones(inverse_surface_tone, inverse_primary_init) >= 6.0
    {
        inverse_primary_init
    } else {
        foreground_tone(inverse_surface_tone, 6.0)
    };

    let secondary_container_tone = if is_dark { 25.0 } else { 90.0 };
    let secondary_tone = resolve_accent_tone(
        if is_dark {
            80.0
        } else {
            t_max_c(secondary_palette)
        },
        secondary_container_tone,
        ref_bg_tone,
        is_dark,
    );
    let on_secondary_tone = foreground_tone(secondary_tone, 6.0);
    let on_secondary_container_tone = foreground_tone(secondary_container_tone, 6.0);

    let tertiary_container_tone =
        t_max_c_clamped(tertiary_palette, 0.0, if is_dark { 93.0 } else { 100.0 });
    let tertiary_tone = resolve_accent_tone(
        if is_dark {
            t_max_c_clamped(tertiary_palette, 0.0, 98.0)
        } else {
            t_max_c(tertiary_palette)
        },
        tertiary_container_tone,
        ref_bg_tone,
        is_dark,
    );
    let on_tertiary_tone = foreground_tone(tertiary_tone, 6.0);
    let on_tertiary_container_tone = foreground_tone(tertiary_container_tone, 6.0);

    let error_container_tone = if is_dark {
        t_min_c_clamped(error_palette, 30.0, 93.0)
    } else {
        t_max_c_clamped(error_palette, 0.0, 90.0)
    };
    let error_tone = resolve_accent_tone(
        if is_dark {
            t_max_c_clamped(error_palette, 0.0, 98.0)
        } else {
            t_max_c(error_palette)
        },
        error_container_tone,
        ref_bg_tone,
        is_dark,
    );
    let on_error_tone = foreground_tone(error_tone, 6.0);
    let on_error_container_tone = foreground_tone(error_container_tone, 4.5);

    let primary_fixed_tone = t_max_c_clamped(primary_palette, 0.0, 90.0);
    let primary_fixed_dim_tone = (primary_fixed_tone - 5.0).clamp(0.0, 100.0);
    let on_primary_fixed_tone = foreground_tone(primary_fixed_dim_tone, 7.0);
    let on_primary_fixed_variant_tone = foreground_tone(primary_fixed_dim_tone, 4.5);

    let secondary_fixed_tone = 90.0_f64;
    let secondary_fixed_dim_tone = (secondary_fixed_tone - 5.0).clamp(0.0, 100.0);
    let on_secondary_fixed_tone = foreground_tone(secondary_fixed_dim_tone, 7.0);
    let on_secondary_fixed_variant_tone = foreground_tone(secondary_fixed_dim_tone, 4.5);

    let tertiary_fixed_tone = t_max_c_clamped(tertiary_palette, 0.0, 100.0);
    let tertiary_fixed_dim_tone = (tertiary_fixed_tone - 5.0).clamp(0.0, 100.0);
    let on_tertiary_fixed_tone = foreground_tone(tertiary_fixed_dim_tone, 7.0);
    let on_tertiary_fixed_variant_tone = foreground_tone(tertiary_fixed_dim_tone, 4.5);

    let primary = argb_to_color(primary_palette.argb(primary_tone, 1.0));
    let surface = argb_to_color(neutral_palette.argb(surface_tone, 1.0));
    let on_surface = argb_to_color(neutral_palette.argb(on_surface_tone, 1.7));
    let surface_container_highest =
        argb_to_color(neutral_palette.argb(surface_container_highest_tone, 1.7));
    let black = argb_to_color(0xFF00_0000);

    MaterialColorScheme {
        is_dark,
        primary,
        on_primary: argb_to_color(primary_palette.argb(on_primary_tone, 1.0)),
        primary_container: argb_to_color(primary_palette.argb(primary_container_tone, 1.0)),
        on_primary_container: argb_to_color(primary_palette.argb(on_primary_container_tone, 1.0)),
        secondary: argb_to_color(secondary_palette.argb(secondary_tone, 1.0)),
        on_secondary: argb_to_color(secondary_palette.argb(on_secondary_tone, 1.0)),
        secondary_container: argb_to_color(secondary_palette.argb(secondary_container_tone, 1.0)),
        on_secondary_container: argb_to_color(
            secondary_palette.argb(on_secondary_container_tone, 1.0),
        ),
        tertiary: argb_to_color(tertiary_palette.argb(tertiary_tone, 1.0)),
        on_tertiary: argb_to_color(tertiary_palette.argb(on_tertiary_tone, 1.0)),
        tertiary_container: argb_to_color(tertiary_palette.argb(tertiary_container_tone, 1.0)),
        on_tertiary_container: argb_to_color(
            tertiary_palette.argb(on_tertiary_container_tone, 1.0),
        ),
        error: argb_to_color(error_palette.argb(error_tone, 1.0)),
        on_error: argb_to_color(error_palette.argb(on_error_tone, 1.0)),
        error_container: argb_to_color(error_palette.argb(error_container_tone, 1.0)),
        on_error_container: argb_to_color(error_palette.argb(on_error_container_tone, 1.0)),
        background: surface,
        on_background: on_surface,
        surface,
        on_surface,
        surface_variant: surface_container_highest,
        on_surface_variant: argb_to_color(neutral_palette.argb(on_surface_variant_tone, 1.7)),
        outline: argb_to_color(neutral_palette.argb(outline_tone, 1.7)),
        outline_variant: argb_to_color(neutral_palette.argb(outline_variant_tone, 1.7)),
        shadow: black,
        scrim: black,
        surface_tint: primary,
        inverse_surface: argb_to_color(neutral_palette.argb(inverse_surface_tone, 1.0)),
        inverse_on_surface: argb_to_color(neutral_palette.argb(inverse_on_surface_tone, 1.0)),
        inverse_primary: argb_to_color(primary_palette.argb(inverse_primary_tone, 1.0)),
        surface_bright: argb_to_color(
            neutral_palette.argb(surface_bright_tone, surface_dim_bright_chroma),
        ),
        surface_dim: argb_to_color(
            neutral_palette.argb(surface_dim_tone, surface_dim_bright_chroma),
        ),
        surface_container: argb_to_color(neutral_palette.argb(surface_container_tone, 1.4)),
        surface_container_high: argb_to_color(
            neutral_palette.argb(surface_container_high_tone, 1.5),
        ),
        surface_container_highest,
        surface_container_low: argb_to_color(
            neutral_palette.argb(surface_container_low_tone, 1.25),
        ),
        surface_container_lowest: argb_to_color(
            neutral_palette.argb(surface_container_lowest_tone, 1.0),
        ),
        primary_fixed: argb_to_color(primary_palette.argb(primary_fixed_tone, 1.0)),
        primary_fixed_dim: argb_to_color(primary_palette.argb(primary_fixed_dim_tone, 1.0)),
        on_primary_fixed: argb_to_color(primary_palette.argb(on_primary_fixed_tone, 1.0)),
        on_primary_fixed_variant: argb_to_color(
            primary_palette.argb(on_primary_fixed_variant_tone, 1.0),
        ),
        secondary_fixed: argb_to_color(secondary_palette.argb(secondary_fixed_tone, 1.0)),
        secondary_fixed_dim: argb_to_color(secondary_palette.argb(secondary_fixed_dim_tone, 1.0)),
        on_secondary_fixed: argb_to_color(secondary_palette.argb(on_secondary_fixed_tone, 1.0)),
        on_secondary_fixed_variant: argb_to_color(
            secondary_palette.argb(on_secondary_fixed_variant_tone, 1.0),
        ),
        tertiary_fixed: argb_to_color(tertiary_palette.argb(tertiary_fixed_tone, 1.0)),
        tertiary_fixed_dim: argb_to_color(tertiary_palette.argb(tertiary_fixed_dim_tone, 1.0)),
        on_tertiary_fixed: argb_to_color(tertiary_palette.argb(on_tertiary_fixed_tone, 1.0)),
        on_tertiary_fixed_variant: argb_to_color(
            tertiary_palette.argb(on_tertiary_fixed_variant_tone, 1.0),
        ),
    }
}
