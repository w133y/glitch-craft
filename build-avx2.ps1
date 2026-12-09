# Збірка для процесорів з AVX2 (x86-64-v3, приблизно 2013+): швидші фільтри й кодування.
# Результат: target\avx2\release\glitch-craft.exe. На старішому процесорі exe покаже
# повідомлення й закриється — для них лишається звичайна збірка (cargo build --release).
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3"
cargo build --release -p gc-app --target-dir target/avx2
