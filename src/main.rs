use clap::Parser;
use colored::*;
use crossbeam_channel::bounded;
use indicatif::{ProgressBar, ProgressStyle};
use num_cpus;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::pubkey::Pubkey;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(feature = "gpu")]
mod gpu;



/// Solana Vanity Address Generator
///
/// Generates beautiful Solana addresses with specified prefix and suffix.
/// Uses multiple threads to maximize CPU usage.
/// Supports GPU mining for Derived Addresses (CreateAccountWithSeed).
#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Prefix string (case-sensitive)
    #[arg(long, default_value = "")]
    prefix: String,

    /// Suffix string (case-sensitive)
    #[arg(long, default_value = "")]
    suffix: String,

    /// CPU percentage to use (1-100)
    #[arg(long, default_value_t = 100)]
    cpu_usage: u8,

    /// Enable GPU mining (Note: Generates Derived Addresses, not standard Keypairs)
    #[arg(long, default_value_t = false)]
    gpu: bool,

    /// Ignore case for matching
    #[arg(long, default_value_t = false)]
    ignore_case: bool,
}

fn main() {
    let args = Args::parse();
    
    // Validation
    if args.prefix.is_empty() && args.suffix.is_empty() {
        eprintln!("{}", "Error: You must specify a --prefix or --suffix!".red());
        return;
    }
    
    // Check for valid Base58 chars approximately
    let base58_alphabet = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let validate = |s: &str, name: &str| {
        for c in s.chars() {
            if !base58_alphabet.contains(c) {
                println!("{}", format!("WARNING: '{}' contains invalid Base58 character '{}'. This pattern will NEVER be found!", name, c).red().bold());
                println!("Valid characters are: {}", base58_alphabet);
                println!("Avoid 0, O, I, l (lowercase L).");
            }
        }
    };
    validate(&args.prefix, "Prefix");
    validate(&args.suffix, "Suffix");
    
    println!("{}", "==========================================".green().bold());
    println!("{} {}", "Solana Vanity Gen".yellow().bold(), "v1.1".white());
    println!("Prefix: '{}'", args.prefix.cyan());
    println!("Suffix: '{}'", args.suffix.cyan());
    if args.gpu {
        println!("Mode: {}", "GPU (Derived Addresses)".magenta().bold());
    } else {
        println!("Mode: {}", "CPU (Standard Keypairs)".green().bold());
    }
    println!("CPU Usage: {}%", args.cpu_usage.to_string().green());
    if args.ignore_case {
        println!("Case Insensitive: {}", "Yes".green());
    }
    println!("{}", "==========================================".green().bold());

    if args.gpu {
        #[cfg(not(feature = "gpu"))]
        {
            println!("{}", "Error: Binary compiled without GPU support (NVCC not found during build).".red());
            println!("Run without --gpu or install CUDA toolkit and rebuild.");
            std::process::exit(1);
        }
        #[cfg(feature = "gpu")]
        run_gpu_mode(&args);
    } else {
        run_cpu_mode(&args);
    }
}

fn run_cpu_mode(args: &Args) {
    // Calculate number of threads
    let total_cpus = num_cpus::get();
    let usage_percent = args.cpu_usage.clamp(1, 100) as f64 / 100.0;
    let num_threads = std::cmp::max(1, (total_cpus as f64 * usage_percent) as usize);
    
    println!("System CPUs: {}", total_cpus);
    println!("Active Mining Threads: {}", num_threads.to_string().green().bold());

    let (tx, rx) = bounded::<Keypair>(1);
    let found_flag = Arc::new(AtomicBool::new(false));
    let attempts = Arc::new(AtomicU64::new(0));

    // Progress Bar
    let pb = ProgressBar::new_spinner();
    pb.set_style(ProgressStyle::default_spinner()
        .template("{spinner:.green} [{elapsed_precise}] {msg} ({per_sec})")
        .unwrap());
    
    // Spawn CPU threads
    for _ in 0..num_threads {
        let tx = tx.clone();
        let found = found_flag.clone();
        let attempts = attempts.clone();
        let prefix = args.prefix.clone();
        let suffix = args.suffix.clone();
        let ignore_case = args.ignore_case;
        
        thread::spawn(move || {
            let mut local_attempts: u64 = 0;
            loop {
                if found.load(Ordering::Relaxed) {
                    break;
                }
                
                let keypair = Keypair::new();
                let pubkey_str = keypair.pubkey().to_string();
                
                let matches = if ignore_case {
                    pubkey_str.to_lowercase().starts_with(&prefix.to_lowercase()) 
                    && pubkey_str.to_lowercase().ends_with(&suffix.to_lowercase())
                } else {
                    pubkey_str.starts_with(&prefix) && pubkey_str.ends_with(&suffix)
                };

                if matches {
                    found.store(true, Ordering::Relaxed);
                    let _ = tx.send(keypair);
                    break;
                }
                
                if local_attempts % 1024 == 0 {
                    attempts.fetch_add(1024, Ordering::Relaxed);
                    if found.load(Ordering::Relaxed) {
                        break;
                    }
                }
                local_attempts += 1;
            }
        });
    }

    // Main loop
    let start = Instant::now();
    loop {
        if let Ok(keypair) = rx.try_recv() {
            pb.finish_and_clear();
            let duration = start.elapsed();
            let count = attempts.load(Ordering::Relaxed);
            let speed = count as f64 / duration.as_secs_f64();
            
            println!("\n{}", "SUCCESS! Wallet Found!".green().bold().on_blue());
            println!("Address: {}", keypair.pubkey().to_string().white().bold());
            println!("Attempts: {}", count);
            println!("Time: {:.2?}", duration);
            println!("Avg Speed: {:.0} key/s", speed);
            
            let filename = format!("{}.json", keypair.pubkey());
            match write_keypair_file(&keypair, &filename) {
                Ok(_) => println!("Saved to: {}", filename.green()),
                Err(e) => println!("Failed to save: {}", e.to_string().red()),
            }

            println!("\nSecret Key (Keep Safe!): {:?}", keypair.to_bytes());
            break;
        }

        if found_flag.load(Ordering::Relaxed) {
             thread::sleep(Duration::from_millis(100));
             continue;
        }

        let count = attempts.load(Ordering::Relaxed);
        pb.set_message(format!("Searching... {} attempts", count));
        pb.tick();
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(feature = "gpu")]
fn run_gpu_mode(args: &Args) {
    println!("{}", "WARNING: GPU mode generates Derived Addresses (via CreateAccountWithSeed).".yellow());
    println!("These require a base keypair to sign/create on-chain.");
    println!("Generating a random base keypair for you now...");
    
    let base_keypair = Keypair::new();
    let owner = Pubkey::default(); // System Program ID (1111..1111) is all zeros
    
    println!("Base Address: {}", base_keypair.pubkey().to_string().cyan());
    println!("{}", "PLEASE SAVE THE BASE KEYPAIR JSON GENERATED AT THE END!".red().bold());

    let found_flag = Arc::new(AtomicBool::new(false));
    let attempts = Arc::new(AtomicU64::new(0));
    let (tx, rx) = bounded::<([u8; 16], u64)>(1);

    // Number of GPUs? Assume 1 for now or check.
    // The kernel code assumes device 0 if we pass 0.
    // We can try to launch on all available GPUs.
    // But for now let's just use GPU 0.
    let num_gpus = 1; 

    // Progress Bar
    let pb = ProgressBar::new_spinner();
    pb.set_style(ProgressStyle::default_spinner()
        .template("{spinner:.green} [{elapsed_precise}] {msg}")
        .unwrap());

    // Launch GPU thread
    for gpu_id in 0..num_gpus {
        let tx = tx.clone();
        let found = found_flag.clone();
        let attempts = attempts.clone();
        let base_pub = base_keypair.pubkey();
        let prefix = args.prefix.clone();
        let suffix = args.suffix.clone();
        let ignore_case = args.ignore_case;
        
        thread::spawn(move || {
            let mut iter = 0;
            loop {
                if found.load(Ordering::Relaxed) {
                    break;
                }
                
                // Run a batch on GPU
                // This call blocks until kernel finishes a batch (10^9 iters or found)
                // Actually kernel runs for long time.
                // We should pass iteration count to seed.
                if let Some((seed, count)) = unsafe { 
                    gpu::run_gpu_miner(gpu_id, &base_pub, &owner, &prefix, &suffix, ignore_case, iter) 
                } {
                    found.store(true, Ordering::Relaxed);
                    let _ = tx.send((seed, count));
                    break;
                }
                
                // If not found, increment attempts (approximate, since kernel does many)
                // Actually kernel does ~10^9 iters?
                // If it returns None, it means it didn't find in that batch?
                // Wait, logic in gpu.rs returns None if count == 0? 
                // We need to propagate actual count.
                // Let's assume 1 batch is many attempts.
                attempts.fetch_add(1000000, Ordering::Relaxed); // Placeholder increment
                iter += 1;
            }
        });
    }
    
    // Also run CPU miner simultaneously? User asked for "simultaneously".
    // "хоучу делать это одновременно на процессоре... и на видеокарте"
    // CPU miner generates standard keys. GPU generates derived.
    // They are different types of addresses!
    // We can't mix them in one output stream easily unless we accept both types.
    // But derived addresses need the base key.
    // If I start CPU miner here, it will find standard keys.
    // GPU will find derived keys.
    // I will launch CPU threads too!
    
    // CPU Logic (Adapted for Standard Keys mixed in?)
    // If CPU finds one, it's a Standard Key (better).
    // If GPU finds one, it's a Derived Key.
    // We can accept either. 
    // BUT we need to distinguish them in output.
    // Let's do it!
    
    // CPU Channel
    let (cpu_tx, cpu_rx) = bounded::<Keypair>(1);
    
    let total_cpus = num_cpus::get();
    let usage_percent = args.cpu_usage.clamp(1, 100) as f64 / 100.0;
    let num_threads = std::cmp::max(1, (total_cpus as f64 * usage_percent) as usize);

    for _ in 0..num_threads {
        let tx = cpu_tx.clone();
        let found = found_flag.clone();
        let prefix = args.prefix.clone();
        let suffix = args.suffix.clone();
        let ignore_case = args.ignore_case;
        thread::spawn(move || {
            let mut local = 0;
            loop {
                 if found.load(Ordering::Relaxed) { break; }
                 let kp = Keypair::new();
                 let s = kp.pubkey().to_string();
                 let matches = if ignore_case {
                    s.to_lowercase().starts_with(&prefix.to_lowercase()) && s.to_lowercase().ends_with(&suffix.to_lowercase())
                 } else {
                    s.starts_with(&prefix) && s.ends_with(&suffix)
                 };
                 if matches {
                     found.store(true, Ordering::Relaxed);
                     let _ = tx.send(kp);
                     break;
                 }
                 local += 1;
            }
        });
    }

    let start = Instant::now();
    loop {
        // Check CPU result
        if let Ok(keypair) = cpu_rx.try_recv() {
             pb.finish_and_clear();
             println!("\n{}", "SUCCESS! Standard Wallet Found (CPU)!".green().bold().on_blue());
             println!("Address: {}", keypair.pubkey().to_string().white().bold());
             println!("Time: {:.2?}", start.elapsed());
             
             let fn_json = format!("{}.json", keypair.pubkey());
             write_keypair_file(&keypair, &fn_json).unwrap();
             println!("Saved to: {}", fn_json.green());
             println!("Secret Key: {:?}", keypair.to_bytes());
             break;
        }

        // Check GPU result
        if let Ok((seed, count)) = rx.try_recv() {
            pb.finish_and_clear();
            println!("\n{}", "SUCCESS! Derived Wallet Found (GPU)!".magenta().bold().on_blue());
            
            // Re-derive address to show
            let derived_pub = Pubkey::create_with_seed(&base_keypair.pubkey(), std::str::from_utf8(&seed).unwrap(), &owner).unwrap();
            
            println!("Address: {}", derived_pub.to_string().white().bold());
            println!("Seed: {:?}", std::str::from_utf8(&seed).unwrap());
            println!("Base Address: {}", base_keypair.pubkey());
            println!("Iterations: {}", count); // This count is from GPU kernel
            
            // Save base keypair
            let fn_base = format!("{}_base.json", base_keypair.pubkey());
            write_keypair_file(&base_keypair, &fn_base).unwrap();
            println!("Saved BASE keypair to: {}", fn_base.green());
            println!("To use this address, you must use CreateAccountWithSeed with this base keypair and seed.");
            break;
        }

        if found_flag.load(Ordering::Relaxed) {
             thread::sleep(Duration::from_millis(100));
             continue;
        }

        pb.tick();
        pb.set_message(format!("Searching... (CPU+GPU)"));
        thread::sleep(Duration::from_millis(100));
    }
}

fn write_keypair_file(keypair: &Keypair, outfile: &str) -> std::io::Result<()> {
    use std::fs::File;
    use std::io::Write;
    let mut f = File::create(outfile)?;
    f.write_all(format!("{:?}", keypair.to_bytes()).as_bytes())?;
    Ok(())
}
