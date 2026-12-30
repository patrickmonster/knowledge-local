"""검증 전용. 공식 리비전의 로컬 PyTorch 모델로 FP32 기준 벡터를 만든다."""
import json
import sys
from pathlib import Path
import torch
from transformers import AutoTokenizer, AutoModel

path, dest = sys.argv[1:]
torch.set_num_threads(3)
tokenizer = AutoTokenizer.from_pretrained(path, local_files_only=True)
model = AutoModel.from_pretrained(path, local_files_only=True, weights_only=True).eval()
texts = [
    "사용자 로그인과 권한을 점검합니다.",
    "How do I reset my password?",
    "Rust에서 task 목록을 정렬한다.",
    "fn main() { println!(\"hello\"); }",
    "한글 경로와 공백이 있는 테스트 프로젝트입니다. " * 85,
    "C++ & [[연결]] #42 @개발자 🚀",
]
with torch.no_grad():
    tokens = tokenizer(texts, padding=True, truncation=True, max_length=512, return_tensors="pt")
    vectors = torch.nn.functional.normalize(model(**tokens).last_hidden_state[:, 0], dim=1)
    assert vectors.shape == (len(texts), 1024)
Path(dest).write_text(json.dumps({"texts": texts, "vectors": vectors.tolist()}, ensure_ascii=False), encoding="utf-8")
