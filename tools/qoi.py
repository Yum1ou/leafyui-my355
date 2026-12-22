"""Minimal QOI (Quite OK Image) encoder/decoder. RGBA8, sRGB."""
import struct
import numpy as np

QOI_OP_INDEX = 0x00
QOI_OP_DIFF = 0x40
QOI_OP_LUMA = 0x80
QOI_OP_RUN = 0xC0
QOI_OP_RGB = 0xFE
QOI_OP_RGBA = 0xFF


def encode(rgba: np.ndarray) -> bytes:
    """rgba: HxWx4 uint8 array (straight alpha)."""
    h, w, _ = rgba.shape
    px = rgba.reshape(-1, 4).astype(np.int32)
    # pack into python ints for speed
    packed = (px[:, 0] << 24) | (px[:, 1] << 16) | (px[:, 2] << 8) | px[:, 3]
    packed = packed.tolist()
    out = bytearray(b"qoif" + struct.pack(">IIBB", w, h, 4, 0))
    index = [0] * 64
    prev = 0x000000FF
    run = 0
    n = len(packed)
    for i in range(n):
        p = packed[i]
        if p == prev:
            run += 1
            if run == 62 or i == n - 1:
                out.append(QOI_OP_RUN | (run - 1))
                run = 0
            continue
        if run:
            out.append(QOI_OP_RUN | (run - 1))
            run = 0
        r = (p >> 24) & 255
        g = (p >> 16) & 255
        b = (p >> 8) & 255
        a = p & 255
        h_ = (r * 3 + g * 5 + b * 7 + a * 11) % 64
        if index[h_] == p:
            out.append(QOI_OP_INDEX | h_)
        else:
            index[h_] = p
            pa = prev & 255
            if a == pa:
                pr = (prev >> 24) & 255
                pg = (prev >> 16) & 255
                pb = (prev >> 8) & 255
                vr = ((r - pr + 128) & 255) - 128
                vg = ((g - pg + 128) & 255) - 128
                vb = ((b - pb + 128) & 255) - 128
                vg_r = vr - vg
                vg_b = vb - vg
                if -2 <= vr <= 1 and -2 <= vg <= 1 and -2 <= vb <= 1:
                    out.append(QOI_OP_DIFF | ((vr + 2) << 4) | ((vg + 2) << 2) | (vb + 2))
                elif -8 <= vg_r <= 7 and -32 <= vg <= 31 and -8 <= vg_b <= 7:
                    out.append(QOI_OP_LUMA | (vg + 32))
                    out.append(((vg_r + 8) << 4) | (vg_b + 8))
                else:
                    out += bytes((QOI_OP_RGB, r, g, b))
            else:
                out += bytes((QOI_OP_RGBA, r, g, b, a))
        prev = p
    out += b"\x00" * 7 + b"\x01"
    return bytes(out)


def save(path, img):
    """img: PIL Image or numpy array."""
    if not isinstance(img, np.ndarray):
        img = np.asarray(img.convert("RGBA"))
    with open(path, "wb") as f:
        f.write(encode(np.ascontiguousarray(img, dtype=np.uint8)))
