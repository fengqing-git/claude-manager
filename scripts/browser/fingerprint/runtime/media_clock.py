"""Check whole capture clocks against Chromium's public timestamp quantization."""

from .media_png import require

PUBLIC_RESOLUTION_US = 100
RESIDUAL_RANGE_US = 2 * PUBLIC_RESOLUTION_US + 2


def check_public_clock(timestamps, period_numerator_us, period_denominator=1):
    require(isinstance(timestamps, list) and 2 <= len(timestamps) <= 96
            and all(type(value) is int and -(2**53) < value < 2**53 for value in timestamps),
            "Capture timestamps must be bounded public integer microseconds")
    require(type(period_numerator_us) is int and 0 < period_numerator_us <= 1000000
            and type(period_denominator) is int and 0 < period_denominator <= 120,
            "A bounded exact native capture period is required")
    require(all(right > left for left, right in zip(timestamps, timestamps[1:])),
            "Actual public capture timestamps must strictly increase")
    # TimeClamper can choose either 100-us bucket edge; audio conversion adds <=1 us.
    residuals = [(value - timestamps[0]) * period_denominator - index * period_numerator_us
                 for index, value in enumerate(timestamps)]
    spread = max(residuals) - min(residuals)
    require(spread <= RESIDUAL_RANGE_US * period_denominator,
            "Whole capture clock drift exceeds public timestamp quantization")
    return {"public_resolution_us": PUBLIC_RESOLUTION_US, "residual_range_bound_us": RESIDUAL_RANGE_US,
            "residual_range_us": spread / period_denominator,
            "maximum_offset_from_first_us": max(map(abs, residuals)) / period_denominator}
