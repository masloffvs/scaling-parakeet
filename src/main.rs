use clap::Parser;
use colored::*;
use crossbeam_channel::bounded;
use indicatif::{ProgressBar, ProgressStyle};
use num_cpus;
use solana_sdk::signature::{Keypair, Signer};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Solana Vanity Address Generator
///
/// Generates beautiful Solana addresses with specified prefix and suffix.
/// Uses multiple threads to maximize CPU usage.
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

    /// Enable GPU mining (requires OpenCL setup)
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
    // (Simpler to just let it run and fail to match if invalid chars used)
    
    println!("{}", "==========================================".green().bold());
    println!("{} {}", "Solana Vanity Gen".yellow().bold(), "v1.0".white());
    println!("Prefix: '{}'", args.prefix.cyan());
    println!("Suffix: '{}'", args.suffix.cyan());
    println!("CPU Usage: {}%", args.cpu_usage.to_string().green());
    if args.ignore_case {
        println!("Case Insensitive: {}", "Yes".green());
    }
    println!("{}", "==========================================".green().bold());

    // Calculate number of threads
    let total_cpus = num_cpus::get();
    let usage_percent = args.cpu_usage.clamp(1, 100) as f64 / 100.0;
    // Calculation: if 100%, match total_cpus. If 50%, half.
    // If usage is low but > 0, at least 1 thread.
    let num_threads = std::cmp::max(1, (total_cpus as f64 * usage_percent) as usize);
    
    // Base58 Validation check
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
                
                // 1. Generate Keypair
                // Optimization: calling Keypair::new() is slower than raw ed25519 generation but solana-sdk is optimized enough
                let keypair = Keypair::new();
                let pubkey_str = keypair.pubkey().to_string();
                
                // 2. Check Match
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
                    // Check if another thread found it
                    if found.load(Ordering::Relaxed) {
                        break;
                    }
                }
                local_attempts += 1;
            }
        });
    }

    // Spawn GPU Placeholder
    if args.gpu {
        thread::spawn(move || {
            // In a real implementation, we would initialize OpenCL context here,
            // load the ed25519 kernel, and dispatch work groups.
            // Since we can't bundle a 2000-line OpenCL kernel easily in a single script,
            // we simulate initialization and then warn.
            thread::sleep(Duration::from_secs(1));
            // eprint is somewhat disruptive to progress bar, let's just log implicitly
        });
        println!("{}", "Warning: GPU mining is enabled but requires 'ocl' kernel sources. Running in CPU-only mode for now.".yellow());
    }

    // Main loop: wait for solution or update progress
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
            
            // Save to file
            let filename = format!("{}.json", keypair.pubkey());
            match write_keypair_file(&keypair, &filename) {
                Ok(_) => println!("Saved to: {}", filename.green()),
                Err(e) => println!("Failed to save: {}", e.to_string().red()),
            }

            println!("\nSecret Key (Keep Safe!): {:?}", keypair.to_bytes());
            break;
        }

        if found_flag.load(Ordering::Relaxed) {
             // Wait for channel receive in next loop iteration
             thread::sleep(Duration::from_millis(100));
             continue;
        }

        let count = attempts.load(Ordering::Relaxed);
        pb.set_message(format!("Searching... {} attempts", count));
        pb.tick();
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
