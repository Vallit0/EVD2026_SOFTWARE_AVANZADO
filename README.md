# lab - 1 
1. Introduccion al cursito
2. Lenguajes de programacion a utilizar: Rust, Go, Spring Boot y .NET Aspire
3. ¿Cómo levantar WSL? 
<img width="404" height="181" alt="image" src="https://github.com/user-attachments/assets/b89e0633-6199-4a74-bbab-844c0fa00674" />

<img width="441" height="244" alt="image" src="https://github.com/user-attachments/assets/68d1e0d0-9885-4540-b3bb-7e9adf1f03fa" />

# Abrir PowerShell en modo Administrador
`wsl --install -d Ubuntu`
`wsl --set-default Ubuntu`
4. Levantemos Rust en WSL 
<img width="835" height="157" alt="image" src="https://github.com/user-attachments/assets/8e53738a-4117-41aa-b059-30354d5efbe8" />
<img width="553" height="59" alt="image" src="https://github.com/user-attachments/assets/6c0c7a4f-d1d3-4cca-bb21-60b45f30f2dc" />
5. Instalemos Cargo 
<img width="555" height="64" alt="image" src="https://github.com/user-attachments/assets/11d50b9d-71c5-494c-96d2-5904237c5f2c" />

```cargo
cargo new hello_cargo
```

```shell
$ cargo build
   Compiling hello_cargo v0.1.0 (file:///projects/hello_cargo)
    Finished dev [unoptimized + debuginfo] target(s) in 2.85 secs
```
```toml
[package]
name = "hello_cargo"
version = "0.1.0"
edition = "2024"

[dependencies]
```
