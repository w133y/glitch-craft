# Build for CPUs with AVX2 (x86-64-v3, roughly 2013+): faster filters and encoding.
# Output: target\avx2\release\glitch-craft.exe. On an older CPU the exe shows
# a message and exits — those keep the regular build (cargo build --release).
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3"
cargo build --release -p gc-app --target-dir target/avx2
