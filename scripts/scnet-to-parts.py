# packs scnet small (https://github.com/starrytong/SCNet, weights scnet_checkpoint_musdb18.ckpt from the v.1.0.6 release of
# https://github.com/ZFTurbo/Music-Source-Separation-Training) into the order native/src/dj/scnet.rs reads it, as 16-bit floats
# usage: scnet-to-parts.py scnet_checkpoint_musdb18.ckpt native/assets/models/scnet.bin
import sys
import numpy as np
import torch

k = torch.load(sys.argv[1], map_location="cpu", weights_only=True)
k = k.get("state", k.get("state_dict", k))
k = {n: v.float().numpy() for n, v in k.items()}
out, used = [], set()


def take(name):
    used.add(name)
    return k[name]


def put(*arrays):
    out.extend(np.ascontiguousarray(a).reshape(-1) for a in arrays)


# every matrix is laid out inputs by outputs, a patch counting its places first and its channels last
def conv(name, halves=False):
    w = take(name + ".weight")
    if halves:  # both halves of what goes in are the same, so their weights are one
        w = w[:, : w.shape[1] // 2] + w[:, w.shape[1] // 2 :]
    w = w.reshape(w.shape[0], w.shape[1], -1).transpose(2, 1, 0)
    put(w, take(name + ".bias"))


def spread(name):
    w = take(name + ".weight")[..., 0]  # in, out, places
    put(w.transpose(2, 0, 1), take(name + ".bias"))


def norm(name):
    put(take(name + ".weight"), take(name + ".bias"))


def lstm(name):
    for way in ("", "_reverse"):
        put(take(f"{name}.weight_ih_l0{way}").T, take(f"{name}.weight_hh_l0{way}").T, take(f"{name}.bias_ih_l0{way}") + take(f"{name}.bias_hh_l0{way}"))


for e in range(3):
    for b in range(3):
        conv(f"encoder.{e}.SDlayer.convs.{b}")
        for d in range(3 - b):
            n = f"encoder.{e}.conv_modules.{b}.layers.{d}."
            norm(n + "0"), conv(n + "1"), conv(n + "3"), norm(n + "4"), conv(n + "6")
    conv(f"encoder.{e}.globalconv")
for i in range(6):
    for path in range(2):
        n = f"separation_net.dp_modules.{i}."
        norm(f"{n}norm_layers.{path}"), lstm(f"{n}lstm_layers.{path}")
        put(take(f"{n}linear_layers.{path}.weight").T, take(f"{n}linear_layers.{path}.bias"))
for d in range(3):
    conv(f"decoder.{d}.0.conv", halves=True)
    for b in range(3):
        spread(f"decoder.{d}.1.convtrs.{b}")
assert used == set(k), set(k) - used
all_ = np.concatenate(out)
assert np.abs(all_).max() < 60000
all_.astype("<f2").tofile(sys.argv[2])
print(len(all_), "numbers")
