fn main() {
    println!("cargo:rerun-if-changed=src/kernels/");
    
    // Check if nvcc is available
    if std::process::Command::new("nvcc").arg("--version").output().is_ok() {
        println!("cargo:rustc-cfg=feature=\"gpu\""); // Enable gpu build config
        
        cc::Build::new()
            .cuda(true)
            .file("src/kernels/utils.cu")
            .file("src/kernels/vanity.cu")
            .file("src/kernels/base58.cu")
            .file("src/kernels/sha256.cu")
            .flag("-cudart=static")
            // Try explicit arch for typical GPUs, or let it default.
            // Using compute_75 (Turing) ensures basic compatibility with modern cards.
            // User can customize if needed.
            .flag("-gencode=arch=compute_75,code=sm_75") 
            .flag("-gencode=arch=compute_80,code=sm_80")
            .flag("-gencode=arch=compute_86,code=sm_86")
            .compile("libvanity.a");

        println!("cargo:rustc-link-search=native=/usr/local/cuda/lib64");
        println!("cargo:rustc-link-lib=cudart");
        println!("cargo:rustc-link-lib=cuda");
    } else {
        println!("cargo:warning=NVCC not found, building without GPU support.");
    }
}
