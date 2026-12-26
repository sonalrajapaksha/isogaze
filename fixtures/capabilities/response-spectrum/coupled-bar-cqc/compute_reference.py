#!/usr/bin/env python3
import math

LAYERS = (
    (0.2, 2.0e8, 100.0),
    (0.2, 4.0e11, 16000.0),
    (0.2, 2.5e6, 60.0),
    (0.2, 1.0e11, 160.0),
)
DAMPING_RATIO = 0.06
SPECTRAL_ACCELERATION = 10.0


def transfer_states(omega):
    displacement = 0.0
    stress = 1.0
    states = [(displacement, stress)]
    for length, modulus, density in LAYERS:
        wave_speed = math.sqrt(modulus / density)
        wavenumber = omega / wave_speed
        cosine = math.cos(wavenumber * length)
        sine = math.sin(wavenumber * length)
        displacement, stress = (
            cosine * displacement + (sine / (modulus * wavenumber)) * stress,
            -(modulus * wavenumber) * sine * displacement + cosine * stress,
        )
        states.append((displacement, stress))
    return states


def axial_eigenvalues(max_hz=1500.0, samples=15000):
    roots = []
    previous_omega = 1.0
    previous_stress = transfer_states(previous_omega)[-1][1]
    upper_omega = 2.0 * math.pi * max_hz
    for step in range(1, samples + 1):
        omega = 1.0 + (upper_omega - 1.0) * step / samples
        stress = transfer_states(omega)[-1][1]
        if previous_stress * stress <= 0.0:
            low, high, low_stress = previous_omega, omega, previous_stress
            for _ in range(80):
                mid = 0.5 * (low + high)
                mid_stress = transfer_states(mid)[-1][1]
                if low_stress * mid_stress <= 0.0:
                    high = mid
                else:
                    low, low_stress = mid, mid_stress
            roots.append(0.5 * (low + high))
        previous_omega, previous_stress = omega, stress
    return roots


def modal_tip_response(omega):
    states = transfer_states(omega)
    modal_mass = 0.0
    participation_integral = 0.0
    for index, (length, modulus, density) in enumerate(LAYERS):
        u0, n0 = states[index]
        wave_speed = math.sqrt(modulus / density)
        wavenumber = omega / wave_speed
        a = u0
        b = n0 / (modulus * wavenumber)
        phase = wavenumber * length
        int_cos = math.sin(phase) / wavenumber
        int_sin = (1.0 - math.cos(phase)) / wavenumber
        int_cos2 = 0.5 * (length + math.sin(2.0 * phase) / (2.0 * wavenumber))
        int_sin2 = 0.5 * (length - math.sin(2.0 * phase) / (2.0 * wavenumber))
        int_cossin = (1.0 - math.cos(2.0 * phase)) / (4.0 * wavenumber)
        participation_integral += density * (a * int_cos + b * int_sin)
        modal_mass += density * (a * a * int_cos2 + 2.0 * a * b * int_cossin + b * b * int_sin2)
    gamma = participation_integral / math.sqrt(modal_mass)
    tip_shape = states[-1][0] / math.sqrt(modal_mass)
    return gamma * tip_shape * SPECTRAL_ACCELERATION / (omega * omega)


def cqc_correlation(freq_i, freq_j, damping):
    ratio = freq_j / freq_i
    numerator = 8.0 * damping * damping * (1.0 + ratio) * (ratio ** 1.5)
    denominator = (1.0 - ratio * ratio) ** 2 + 4.0 * damping * damping * ratio * (1.0 + ratio) ** 2
    return numerator / denominator


def compute_reference(mode_count=4):
    omegas = axial_eigenvalues()[:mode_count]
    frequencies = [omega / (2.0 * math.pi) for omega in omegas]
    responses = [modal_tip_response(omega) for omega in omegas]
    srss = math.sqrt(sum(value * value for value in responses))
    cqc = math.sqrt(
        sum(
            cqc_correlation(frequencies[i], frequencies[j], DAMPING_RATIO) * responses[i] * responses[j]
            for i in range(mode_count)
            for j in range(mode_count)
        )
    )
    return {
        "frequencies_hz": frequencies,
        "modal_responses_m": responses,
        "cqc_m": cqc,
        "srss_m": srss,
        "first_mode_m": abs(responses[0]),
    }


if __name__ == "__main__":
    print(compute_reference())
