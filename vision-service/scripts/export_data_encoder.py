"""Export a frozen local DINOv3 encoder for offline Vision Service training."""

import argparse
from hashlib import file_digest
import json
from pathlib import Path
import tempfile

import numpy as np
import onnxruntime as ort
from safetensors.torch import load_file
import timm
import torch
from torch import nn


class SpatialEncoder(nn.Module):
    def __init__(self, backbone):
        super().__init__()
        self.backbone = backbone

    def forward(self, image):
        tokens = self.backbone.forward_features(image)
        patches = tokens[:, self.backbone.num_prefix_tokens:, :]
        grid = patches.transpose(1, 2).reshape(1, self.backbone.num_features, 16, 16)
        pooled = nn.functional.avg_pool2d(grid, kernel_size=4).flatten(1)
        return torch.cat((tokens[:, 0], pooled), dim=1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--weights", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--backbone", default="vit_base_patch16_dinov3.lvd1689m",
                        choices=("vit_small_patch16_dinov3.lvd1689m", "vit_base_patch16_dinov3.lvd1689m"))
    args = parser.parse_args()
    if args.output.exists():
        parser.error("Choose a new encoder output directory")
    torch.set_num_threads(4)
    backbone = timm.create_model(args.backbone, pretrained=False, num_classes=0, img_size=256)
    backbone.load_state_dict(load_file(args.weights))
    model = SpatialEncoder(backbone).eval()
    example = torch.rand((1, 3, 256, 256), generator=torch.Generator().manual_seed(7))
    with torch.inference_mode():
        reference = model(example).numpy()
    preprocessing = timm.data.resolve_model_data_config(backbone)
    with args.weights.open("rb") as weights:
        digest = file_digest(weights, "sha256").hexdigest()
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.output.parent) as temp:
        target = Path(temp) / "export"
        target.mkdir()
        graph = target / "encoder.onnx"
        torch.onnx.export(model, example, str(graph), input_names=["image"],
                          output_names=["features"], opset_version=17, dynamo=False)
        session = ort.InferenceSession(str(graph), providers=["CPUExecutionProvider"])
        output = session.run(["features"], {"image": example.numpy()})[0]
        np.testing.assert_allclose(output, reference, rtol=2e-3, atol=2e-3)
        manifest = {"version": 1, "contract_version": 1, "encoder": {
            "name": args.backbone, "version": f"{args.backbone}-spatial256-{digest[:16]}",
            "path": graph.name, "weights_sha256": digest,
            "input": {"name": "image", "shape": [1, 3, 256, 256], "dtype": "float32"},
            "output": {"name": "features", "shape": list(output.shape), "dtype": "float32"},
            "preprocessing": {"resize": [256, 256], "mean": preprocessing["mean"], "std": preprocessing["std"],
                              "layout": "CHW", "channel_first": True},
        }}
        (target / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        target.rename(args.output)
    print(f"{args.output}: {reference.shape}, ONNX max error {np.max(np.abs(output - reference)):.6f}")


if __name__ == "__main__":
    main()
