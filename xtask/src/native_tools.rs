//! Lo que `cargo xtask fetch-native` hace fuera de este proceso (ver
//! `native.rs`): descargar con `curl` y, con PowerShell 7 (`pwsh`), listar un
//! archivo comprimido, sacar de él los archivos que se le nombran y leer la
//! firma Authenticode de un archivo.
//!
//! Todo pasa por el trait `Tools`, para que los tests de `native.rs` prueben
//! la instalación entera con unas herramientas de mentira, sin red y sin
//! PowerShell. `SystemTools` son las de verdad.
//!
//! Reglas que cumple este archivo, cada una con su test:
//!
//! - Solo se pide por HTTPS y solo a los hosts de `HOSTS` (`allowed_url`).
//!   `curl` se lanza sin seguir redirecciones, con el protocolo limitado a
//!   HTTPS y sin leer el archivo de configuración de quien lo ejecuta
//!   (`curl_arguments`). `build-ghostty` descarga con la misma función,
//!   `curl_download`, y con sus propios hosts (ver `build_ghostty.rs`).
//! - Lo descargado tiene un tamaño máximo. `curl` lo sabe (`--max-filesize`),
//!   y además aquí se deja de leer en cuanto llega un byte de más
//!   (`read_limited`) y se corta a `curl` (`received`): lo descargado pasa
//!   por la memoria de este proceso, no va directo a un archivo. Si `curl`
//!   acaba mal, lo que escribió no vale aunque parezca entero.
//! - Las rutas llegan a PowerShell en variables de entorno. El texto de cada
//!   guion es una constante: nunca se le pega una ruta ni ningún otro dato.
//! - Del archivo comprimido solo se sacan las entradas que se nombran, cada
//!   una al sitio que dice quien llama y no al que diga el archivo. No se usa
//!   la función que lo descomprime entero.
//! - Nada de lo descargado se ejecuta. Los dos únicos programas que se lanzan
//!   son `curl` y `pwsh`, y los guiones solo abren archivos para leerlos.
//!   Leer la firma de un ejecutable no lo ejecuta.
//!
//! Lo que esto no ve: qué programa hay detrás de los nombres `curl` y `pwsh`
//! en la máquina, ni el proxy o los certificados que `curl` tome del entorno.
//! Lo que se descarga se comprueba después con un hash fijado, así que un
//! `curl` que mienta no cuela un archivo distinto.
//!
//! Dónde se buscan los dos en Windows: primero en la carpeta del propio
//! `xtask.exe`, después en System32 y en la carpeta de Windows y, lo último,
//! en el `PATH`. Es el orden de `Command` cuando no se le cambia el `PATH`
//! (leído en `search_paths`, en la biblioteca estándar de Rust 1.100.1, y
//! medido el 2026-12-19 con un programa que los lanza igual que este
//! archivo, salvo el paso de la carpeta de Windows). Por eso el `curl` que
//! se lanza es el de Windows aunque el shell tenga otro delante, como el de
//! Git en Git Bash; `pwsh` no está en System32 y sale del `PATH`; y un
//! `curl.exe` o un `pwsh.exe` que alguien deje en `target/debug/`, junto a
//! `xtask.exe`, gana a los dos. Quien puede escribir ahí puede cambiar
//! también `xtask.exe`.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};

use serde::{Deserialize, Deserializer, Serialize};

use crate::cargo_config::visible;

/// Los únicos hosts a los que se piden archivos: el de los paquetes de
/// nuget.org y el de las versiones publicadas de libghostty.
pub const HOSTS: [&str; 2] = ["api.nuget.org", "release.files.ghostty.org"];

/// Con qué se descarga. Windows 10 y 11 lo traen en System32, y los runners
/// de CI también. Se lanza por su nombre: dónde se busca está al principio
/// de este archivo.
const CURL: &str = "curl";

/// PowerShell 7. Hace falta de todos modos para leer la firma Authenticode,
/// así que también abre los archivos comprimidos: el `tar` de un runner de
/// Windows puede ser el de Git, que no abre un zip.
const POWERSHELL: &str = "pwsh";

/// Lo que va delante del guion: sin el perfil de quien lo ejecuta y sin
/// preguntar nada.
const POWERSHELL_ARGS: [&str; 4] = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"];

/// Las variables de entorno por las que cada guion recibe sus datos.
const ARCHIVE_VARIABLE: &str = "TG_NATIVE_ARCHIVE";
const ROOT_VARIABLE: &str = "TG_NATIVE_ROOT";
const PLAN_VARIABLE: &str = "TG_NATIVE_PLAN";
const FILE_VARIABLE: &str = "TG_NATIVE_FILE";

/// Escribe los nombres de todas las entradas del archivo comprimido, como una
/// lista JSON en ASCII. Un `.nupkg` es un zip.
const LIST_SCRIPT: &str = concat!(
    "$ErrorActionPreference = 'Stop'; ",
    "Add-Type -AssemblyName System.IO.Compression.FileSystem; ",
    "$zip = [System.IO.Compression.ZipFile]::OpenRead($env:TG_NATIVE_ARCHIVE); ",
    "try { $names = @($zip.Entries | ForEach-Object { $_.FullName }) } ",
    "finally { $zip.Dispose() }; ",
    "ConvertTo-Json -Compress -EscapeHandling EscapeNonAscii -InputObject $names",
);

/// Saca las entradas del plan, una a una y por su nombre exacto, cada una al
/// archivo que dice el plan dentro de la carpeta de destino. No sobrescribe:
/// si el archivo ya existe, falla.
const EXTRACT_SCRIPT: &str = concat!(
    "$ErrorActionPreference = 'Stop'; ",
    "Add-Type -AssemblyName System.IO.Compression.FileSystem; ",
    "$plan = @(ConvertFrom-Json -InputObject $env:TG_NATIVE_PLAN); ",
    "$zip = [System.IO.Compression.ZipFile]::OpenRead($env:TG_NATIVE_ARCHIVE); ",
    "try { foreach ($item in $plan) { ",
    "$found = @($zip.Entries | Where-Object { ",
    "[string]::Equals($_.FullName, $item.entry, [System.StringComparison]::Ordinal) }); ",
    "if ($found.Count -ne 1) { throw ('no hay exactamente una entrada llamada ' + $item.entry) }; ",
    "$to = [System.IO.Path]::Combine($env:TG_NATIVE_ROOT, $item.to); ",
    "[System.IO.Compression.ZipFileExtensions]::ExtractToFile($found[0], $to, $false) ",
    "} } finally { $zip.Dispose() }",
);

/// Escribe el estado de la firma Authenticode del archivo y el nombre del
/// certificado que lo firma, como un objeto JSON en ASCII.
const SIGNATURE_SCRIPT: &str = concat!(
    "$ErrorActionPreference = 'Stop'; ",
    "$signature = Get-AuthenticodeSignature -LiteralPath $env:TG_NATIVE_FILE; ",
    "$subject = $null; ",
    "if ($null -ne $signature.SignerCertificate) ",
    "{ $subject = [string]$signature.SignerCertificate.Subject }; ",
    "ConvertTo-Json -Compress -EscapeHandling EscapeNonAscii -InputObject ",
    "([ordered]@{ status = [string]$signature.Status; subject = $subject })",
);

/// Las herramientas de fuera que necesita `fetch-native`.
pub trait Tools {
    /// Pide `url` y devuelve lo que llega, que no puede pasar de `limit`
    /// bytes.
    fn download(&mut self, url: &str, limit: u64) -> Result<Vec<u8>, String>;

    /// Los nombres de todas las entradas del archivo comprimido `archive`,
    /// tal como están escritos en él.
    fn entries(&mut self, archive: &Path) -> Result<Vec<String>, String>;

    /// Saca de `archive` las entradas de `plan`, y solo esas, cada una al
    /// archivo que dice, dentro de la carpeta `root`. Las carpetas tienen que
    /// existir ya, y los archivos, no.
    fn extract(&mut self, archive: &Path, root: &Path, plan: &[Extraction]) -> Result<(), String>;

    /// La firma Authenticode de `file`. Leerla no ejecuta el archivo.
    fn signature(&mut self, file: &Path) -> Result<Signature, String>;
}

/// Una entrada que hay que sacar de un archivo comprimido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Extraction {
    /// El nombre exacto de la entrada dentro del archivo comprimido.
    pub entry: String,
    /// Dónde se deja, visto desde la carpeta de destino y escrito con `/`.
    pub to: String,
}

/// Lo que dice `Get-AuthenticodeSignature` de un archivo.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    /// El estado, como texto: `Valid`, `NotSigned`, `HashMismatch`,
    /// `NotTrusted`, `UnknownError`...
    pub status: String,
    /// El nombre del certificado que firma (`SignerCertificate.Subject`), o
    /// `None` si el archivo no lleva ninguno. El campo tiene que estar en lo
    /// que se lee, aunque sea con `null`: sin `present`, serde daría por
    /// bueno que faltara.
    #[serde(deserialize_with = "present")]
    pub subject: Option<String>,
}

/// Lee un campo que puede valer `null` y que no puede faltar.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

impl Signature {
    /// Lee lo que escribe `SIGNATURE_SCRIPT`: un único objeto JSON con
    /// `status` y `subject`, y nada más.
    pub fn parse(output: &str) -> Result<Self, String> {
        serde_json::from_str(output.trim()).map_err(|error| {
            format!(
                "no se entiende lo que contestó `{POWERSHELL}` sobre la firma ({error}): `{}`",
                excerpt(output)
            )
        })
    }

    /// `Ok` si la firma es válida y el certificado es de `organization`: el
    /// estado es exactamente `Valid`, y el nombre del certificado lleva una
    /// sola organización (`O=`), que es exactamente esa.
    ///
    /// Se compara el valor entero y no un trozo: `O=Microsoft Corporation
    /// Fake` no es Microsoft, ni lo es un nombre que lleve ese texto dentro
    /// de otro campo.
    pub fn signed_by(&self, organization: &str) -> Result<(), String> {
        if self.status != "Valid" {
            return Err(format!(
                "la firma no es válida: su estado es `{}` y tiene que ser `Valid`",
                visible(&self.status)
            ));
        }
        let Some(subject) = &self.subject else {
            return Err("la firma no lleva certificado".to_owned());
        };
        let found = organizations(subject)?;
        if found.len() == 1 && found[0] == organization {
            Ok(())
        } else {
            Err(format!(
                "el certificado que firma no es de `{organization}`: su nombre es `{}`",
                visible(subject)
            ))
        }
    }
}

/// Los valores de los campos `O=` de `subject`, el nombre de un certificado
/// tal como lo escribe .NET: campos `CLAVE=VALOR` separados por comas, con el
/// valor entre comillas dobles si lleva una coma u otro carácter especial, y
/// las comillas de dentro, repetidas.
///
/// Lo que no encaja en esa forma es un error, para que un nombre raro no
/// pase por bueno: un campo sin `=`, unas comillas sin cerrar o texto detrás
/// de las comillas de cierre. Un campo con varios valores unidos por `+`
/// queda como un solo valor, que no coincidirá con ninguna organización.
fn organizations(subject: &str) -> Result<Vec<String>, String> {
    let malformed = || {
        format!(
            "no se entiende el nombre del certificado que firma: `{}`",
            visible(subject)
        )
    };
    let mut found = Vec::new();
    let mut rest = subject;
    while !rest.trim().is_empty() {
        let (key, after) = rest.split_once('=').ok_or_else(malformed)?;
        let after = after.trim_start();
        let (value, remaining) = match after.strip_prefix('"') {
            Some(quoted) => {
                let (value, end) = quoted_value(quoted).ok_or_else(malformed)?;
                let remaining = quoted[end..].trim_start();
                // Detrás de las comillas de cierre, una coma o nada.
                match remaining.strip_prefix(',') {
                    Some(remaining) => (value, remaining),
                    None if remaining.is_empty() => (value, remaining),
                    None => return Err(malformed()),
                }
            }
            None => {
                let (value, remaining) = after.split_once(',').unwrap_or((after, ""));
                // .NET pone entre comillas el valor que lleva unas dentro.
                if value.contains('"') {
                    return Err(malformed());
                }
                (value.trim_end().to_owned(), remaining)
            }
        };
        let key = key.trim();
        if key.is_empty() || key.contains(['"', ',']) {
            return Err(malformed());
        }
        if key == "O" {
            found.push(value);
        }
        rest = remaining;
    }
    Ok(found)
}

/// El valor entre comillas con el que empieza `quoted`, que es lo que sigue a
/// las comillas de apertura, y cuántos bytes ocupa contando las de cierre.
/// Unas comillas repetidas son unas comillas dentro del valor. `None` si no
/// se cierran.
fn quoted_value(quoted: &str) -> Option<(String, usize)> {
    let mut value = String::new();
    let mut characters = quoted.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        if character != '"' {
            value.push(character);
        } else if characters.peek().is_some_and(|(_, next)| *next == '"') {
            value.push('"');
            characters.next();
        } else {
            return Some((value, index + 1));
        }
    }
    None
}

/// Lee lo que escribe `LIST_SCRIPT`: una lista JSON de cadenas, y nada más.
fn parse_entries(output: &str) -> Result<Vec<String>, String> {
    serde_json::from_str(output.trim()).map_err(|error| {
        format!(
            "no se entiende la lista de entradas que escribió `{POWERSHELL}` ({error}): `{}`",
            excerpt(output)
        )
    })
}

/// El principio de `text`, con lo que no se ve a la vista, para un mensaje.
pub fn excerpt(text: &str) -> String {
    const LIMIT: usize = 300;
    let text = text.trim();
    if text.chars().count() <= LIMIT {
        return visible(text);
    }
    let start: String = text.chars().take(LIMIT).collect();
    format!("{}…", visible(&start))
}

/// `Ok` si `url` es una dirección que `fetch-native` puede pedir: la de
/// `allowed_url_in` con los hosts de `HOSTS`.
pub fn allowed_url(url: &str) -> Result<(), String> {
    allowed_url_in(url, &HOSTS)
}

/// `Ok` si `url` es una dirección que se puede pedir a uno de `hosts`: HTTPS,
/// uno de esos hosts escrito tal cual, y una ruta hecha solo de letras ASCII,
/// cifras, `.`, `_`, `-` y `/`, sin tramos vacíos ni hechos de puntos.
/// Un tramo puede empezar además por `@`, como el ámbito de un paquete en el
/// registro de npm (`first_screens.rs`).
///
/// Queda fuera todo lo demás que cabe en una dirección: otro protocolo, un
/// puerto, un usuario delante del host (`https://host-bueno@otro/`), una
/// consulta, un fragmento o un carácter escapado. `build_ghostty.rs` la usa
/// con sus propios hosts.
pub fn allowed_url_in(url: &str, hosts: &[&str]) -> Result<(), String> {
    let refuse = |reason: &str| Err(format!("no se pide `{}`: {reason}", visible(url)));
    let Some(rest) = url.strip_prefix("https://") else {
        return refuse("solo se descarga por HTTPS");
    };
    let Some((host, path)) = rest.split_once('/') else {
        return refuse("no lleva la ruta de un archivo");
    };
    if !hosts.contains(&host) {
        let names: Vec<String> = hosts.iter().map(|host| format!("`{host}`")).collect();
        return refuse(&format!("solo se descarga de {}", names.join(" y de ")));
    }
    let plain =
        |character: char| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-');
    let parts = || {
        let parts = path.split('/');
        parts.map(|part| part.strip_prefix('@').unwrap_or(part))
    };
    if !parts().all(|part| part.chars().all(plain)) {
        return refuse(
            "la ruta lleva un carácter que no es letra ASCII, cifra, `.`, `_`, `-` o `/`, ni una \
             `@` al principio de un tramo",
        );
    }
    if parts().any(|part| part.chars().all(|character| character == '.')) {
        return refuse("la ruta lleva un tramo vacío o hecho de puntos");
    }
    Ok(())
}

/// Los argumentos con los que se lanza `curl` para pedir `url`, que no puede
/// pasar de `limit` bytes. La salida va a la salida estándar, que lee
/// `read_limited`.
///
/// - `--disable`, el primero, que es donde `curl` lo exige: no lee el archivo
///   de configuración de quien lo ejecuta, que podría añadir cualquier otra
///   opción.
/// - `--proto =https`: ningún otro protocolo, ni siquiera HTTP.
/// - Sin `--location`: no sigue ninguna redirección, ni a otro host ni a otro
///   protocolo. `--proto-redir =https` y `--max-redirs 0` dicen lo mismo por
///   si algo la activara.
/// - `--fail`: una respuesta de error del servidor es un fallo, no un archivo.
/// - `--max-filesize`: si el servidor anuncia un tamaño mayor, ni empieza.
/// - Sin `--retry`: con la salida en una tubería, un reintento a medias
///   dejaría los bytes del primer intento delante de los del segundo.
/// - Sin `--insecure`: el certificado del servidor se comprueba.
fn curl_arguments(url: &str, limit: u64) -> Vec<String> {
    [
        "--disable",
        "--fail",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-redirs",
        "0",
        "--tlsv1.2",
        "--max-filesize",
        &limit.to_string(),
        "--connect-timeout",
        "30",
        "--max-time",
        "600",
        "--output",
        "-",
        "--url",
        url,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Lee `source` hasta el final, sin pasar nunca de `limit` bytes: en cuanto
/// llega uno de más deja de leer y devuelve un error.
fn read_limited(source: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    source
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("no se pudo leer lo descargado: {error}"))?;
    if u64::try_from(bytes.len()).is_ok_and(|length| length <= limit) {
        Ok(bytes)
    } else {
        Err(format!(
            "llegaron más de {limit} bytes, que es el tamaño máximo admitido"
        ))
    }
}

/// El programa que descarga, visto desde `received`: se le puede cortar y se
/// puede esperar a que acabe. Es el `curl` que lanza `download`; en los
/// tests, uno de mentira.
trait Transfer {
    /// Lo corta, si sigue en marcha.
    fn kill(&mut self) -> io::Result<()>;

    /// Espera a que acabe y dice cómo acabó.
    fn wait(&mut self) -> io::Result<ExitStatus>;
}

impl Transfer for Child {
    fn kill(&mut self) -> io::Result<()> {
        Child::kill(self)
    }

    fn wait(&mut self) -> io::Result<ExitStatus> {
        Child::wait(self)
    }
}

/// Lo que el programa `transfer` escribió por `output` al pedir `url`. Vale
/// si no pasa de `limit` bytes y el programa acabó bien.
///
/// Si llega un byte de más, o no hay salida que leer, se corta el programa
/// sin esperar a que acabe de descargar. Si el programa acaba mal, lo que
/// escribió no vale aunque parezca entero: `curl` acaba mal cuando la
/// descarga se corta o el servidor contesta con un error.
fn received(
    output: Option<impl Read>,
    limit: u64,
    url: &str,
    transfer: &mut dyn Transfer,
) -> Result<Vec<u8>, String> {
    let read = match output {
        Some(output) => read_limited(output, limit),
        None => Err(format!("no se pudo leer la salida de `{CURL}`")),
    };
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(error) => {
            // No se le deja seguir descargando lo que ya no se va a leer.
            let _ = transfer.kill();
            let _ = transfer.wait();
            return Err(format!("{error} (al pedir {url})"));
        }
    };
    let status = transfer
        .wait()
        .map_err(|error| format!("no se pudo esperar a `{CURL}`: {error}"))?;
    if status.success() {
        Ok(bytes)
    } else {
        Err(format!(
            "`{CURL}` falló al pedir {url} ({status}). Su mensaje está justo encima. Hace falta \
             red, y que el host responda sin redirigir a otro sitio"
        ))
    }
}

/// Por qué no se admite `name`, el nombre de una entrada de un archivo
/// comprimido, o `None` si se admite.
///
/// No se admite una ruta absoluta, una con unidad (ni ningún otro `:`, que en
/// Windows también nombra un flujo alternativo de un archivo), una que suba
/// con `..` ni un tramo hecho solo de puntos y espacios, que Windows puede
/// leer como `..`. Los tramos se cuentan con `/` y con `\`. Un tramo vacío sí
/// se admite: el nombre de una carpeta acaba en `/`.
pub fn entry_problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("no tiene nombre");
    }
    if name.starts_with(['/', '\\']) {
        return Some("es una ruta absoluta");
    }
    if name.contains(':') {
        return Some("lleva `:`, que es una unidad o un flujo alternativo");
    }
    if name.chars().any(char::is_control) {
        return Some("lleva un carácter de control");
    }
    let climbs = |part: &str| {
        !part.is_empty() && part.chars().all(|character| matches!(character, '.' | ' '))
    };
    if name.split(['/', '\\']).any(climbs) {
        return Some("lleva un tramo `..` o uno hecho solo de puntos y espacios");
    }
    None
}

/// Por qué no se puede dejar un archivo en `to`, una ruta vista desde la
/// carpeta de destino, o `None` si se puede. Además de lo que exige
/// `entry_problem`, tiene que estar escrita con `/` y sin tramos vacíos.
pub fn destination_problem(to: &str) -> Option<&'static str> {
    if let Some(problem) = entry_problem(to) {
        return Some(problem);
    }
    if to.contains('\\') || to.split('/').any(str::is_empty) {
        return Some("no es una ruta relativa escrita con `/` y sin tramos vacíos");
    }
    None
}

/// `pwsh` listo para ejecutar `script`, con sus datos en las variables de
/// entorno `variables`. El guion va tal cual, como un único argumento: nada
/// de `variables` se escribe dentro de él.
fn powershell_command(script: &'static str, variables: &[(&str, &OsStr)]) -> Command {
    let mut command = Command::new(POWERSHELL);
    command
        .args(POWERSHELL_ARGS)
        .arg(script)
        .stdin(Stdio::null())
        // Sin colores en los mensajes de error, que aquí se leen como texto.
        .env("NO_COLOR", "1");
    for (name, value) in variables {
        command.env(name, value);
    }
    command
}

/// Ejecuta `script` con `pwsh` y devuelve lo que escribió. `task` dice para
/// qué, en infinitivo, para los mensajes.
fn powershell(
    task: &str,
    script: &'static str,
    variables: &[(&str, &OsStr)],
) -> Result<String, String> {
    let output = powershell_command(script, variables)
        .output()
        .map_err(|error| {
            format!(
                "no se pudo ejecutar `{POWERSHELL}` para {task}: {error}. Hace falta PowerShell 7 \
                 en el PATH"
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "`{POWERSHELL}` falló al {task} ({}): {}",
            output.status,
            excerpt(&String::from_utf8_lossy(&output.stderr))
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| format!("`{POWERSHELL}` escribió algo que no es UTF-8 al {task}"))
}

/// Pide `url` con `curl`, si es una dirección admitida para `hosts` (ver
/// `allowed_url_in`), y devuelve lo que llega, que no puede pasar de `limit`
/// bytes. Es la descarga de `fetch-native` y la de `build-ghostty`, con las
/// reglas del principio de este archivo.
pub fn curl_download(url: &str, limit: u64, hosts: &[&str]) -> Result<Vec<u8>, String> {
    allowed_url_in(url, hosts)?;
    let mut child = Command::new(CURL)
        .args(curl_arguments(url, limit))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| {
            if cfg!(windows) {
                format!(
                    "no se pudo ejecutar `{CURL}`: {error}. Windows 10 y 11 lo traen en \
                     System32. Se busca junto a `xtask.exe`, en System32, en la carpeta de \
                     Windows y, lo último, en el PATH"
                )
            } else {
                format!("no se pudo ejecutar `{CURL}`: {error}. Se busca en el PATH")
            }
        })?;
    let output = child.stdout.take();
    received(output, limit, url, &mut child)
}

/// Las herramientas de verdad: `curl` y `pwsh`.
pub struct SystemTools;

impl Tools for SystemTools {
    fn download(&mut self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        curl_download(url, limit, &HOSTS)
    }

    fn entries(&mut self, archive: &Path) -> Result<Vec<String>, String> {
        let output = powershell(
            "listar el archivo descargado",
            LIST_SCRIPT,
            &[(ARCHIVE_VARIABLE, archive.as_os_str())],
        )?;
        parse_entries(&output)
    }

    fn extract(&mut self, archive: &Path, root: &Path, plan: &[Extraction]) -> Result<(), String> {
        for item in plan {
            if let Some(problem) = destination_problem(&item.to) {
                return Err(format!(
                    "no se saca `{}` a `{}`: el destino {problem}",
                    visible(&item.entry),
                    visible(&item.to)
                ));
            }
        }
        let plan = serde_json::to_string(plan).map_err(|error| {
            format!("no se pudo escribir la lista de lo que hay que sacar: {error}")
        })?;
        powershell(
            "sacar los archivos del descargado",
            EXTRACT_SCRIPT,
            &[
                (ARCHIVE_VARIABLE, archive.as_os_str()),
                (ROOT_VARIABLE, root.as_os_str()),
                (PLAN_VARIABLE, OsStr::new(&plan)),
            ],
        )?;
        Ok(())
    }

    fn signature(&mut self, file: &Path) -> Result<Signature, String> {
        let output = powershell(
            "leer la firma de un archivo",
            SIGNATURE_SCRIPT,
            &[(FILE_VARIABLE, file.as_os_str())],
        )?;
        Signature::parse(&output)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;

    use super::*;
    use crate::testing::{TempFolder, cargo};

    const MICROSOFT: &str = "Microsoft Corporation";

    /// El nombre del certificado con el que Microsoft firma el par.
    const MICROSOFT_SUBJECT: &str =
        "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US";

    /// Lo que escribió `SIGNATURE_SCRIPT` con PowerShell 7.6.11 sobre el
    /// `conpty.dll` y el `OpenConsole.exe` del par 1.25.261109001, copiado el
    /// 2026-12-19. Las dos salidas fueron iguales.
    const SIGNED_OUTPUT: &str = "{\"status\":\"Valid\",\"subject\":\"CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US\"}\r\n";

    /// Lo mismo sobre la DLL de libghostty-vt 1.0.2, que viene sin firma.
    const UNSIGNED_OUTPUT: &str = "{\"status\":\"NotSigned\",\"subject\":null}\r\n";

    /// Y sobre un archivo de cuatro letras con nombre de ejecutable.
    const NOT_A_PROGRAM_OUTPUT: &str = "{\"status\":\"UnknownError\",\"subject\":null}\r\n";

    fn signature(status: &str, subject: Option<&str>) -> Signature {
        Signature {
            status: status.to_owned(),
            subject: subject.map(str::to_owned),
        }
    }

    // ---------------------------------------------------------------
    // La firma
    // ---------------------------------------------------------------

    #[test]
    fn la_salida_real_de_un_archivo_firmado_por_microsoft_pasa() {
        let parsed = Signature::parse(SIGNED_OUTPUT).unwrap();

        assert_eq!(parsed.status, "Valid");
        assert_eq!(parsed.subject.as_deref(), Some(MICROSOFT_SUBJECT));
        assert_eq!(parsed.signed_by(MICROSOFT), Ok(()));
        // Sin el salto final, o con espacios alrededor, es lo mismo.
        assert_eq!(Signature::parse(SIGNED_OUTPUT.trim()), Ok(parsed.clone()));
        assert_eq!(
            Signature::parse(&format!("\n  {SIGNED_OUTPUT}\n")),
            Ok(parsed)
        );
    }

    #[test]
    fn las_salidas_reales_de_archivos_sin_firma_no_pasan() {
        for output in [UNSIGNED_OUTPUT, NOT_A_PROGRAM_OUTPUT] {
            let parsed = Signature::parse(output).unwrap();

            assert_eq!(parsed.subject, None);
            let error = parsed.signed_by(MICROSOFT).unwrap_err();
            assert!(error.contains(&parsed.status), "{error}");
            assert!(error.contains("`Valid`"), "{error}");
        }
    }

    #[test]
    fn un_estado_que_no_es_valid_no_pasa_aunque_el_certificado_sea_de_microsoft() {
        for status in [
            "HashMismatch",
            "NotTrusted",
            "NotSigned",
            "UnknownError",
            "NotSupportedFileFormat",
            "Incompatible",
            // Parecidos a `Valid`, que tiene que ser exacto.
            "valid",
            "VALID",
            "Valid ",
            " Valid",
            "Valido",
            "NotValid",
            "0",
            "",
        ] {
            let error = signature(status, Some(MICROSOFT_SUBJECT))
                .signed_by(MICROSOFT)
                .expect_err(status);
            assert!(error.contains("no es válida"), "{error}");
        }
    }

    #[test]
    fn una_firma_valida_de_otro_no_pasa() {
        for subject in [
            // Otra organización.
            "CN=Otra Empresa, O=Otra Empresa, C=US",
            // El nombre de Microsoft solo en otro campo.
            "CN=Microsoft Corporation, O=Otra Empresa, C=US",
            "CN=Microsoft Corporation, OU=Microsoft Corporation, C=US",
            "CN=Microsoft Corporation",
            // Parecido: más largo, más corto, con otras mayúsculas.
            "CN=x, O=Microsoft Corporation Fake, C=US",
            "CN=x, O=Microsoft Corporatio, C=US",
            "CN=x, O=Microsoft, C=US",
            "CN=x, O=microsoft corporation, C=US",
            "CN=x, O=Microsoft  Corporation, C=US",
            // El texto buscado, dentro del valor de otro campo.
            "CN=\"x, O=Microsoft Corporation\", O=Otra Empresa, C=US",
            "CN=\"O=Microsoft Corporation\", C=US",
            // Dos organizaciones, aunque una sea la buena.
            "O=Microsoft Corporation, O=Otra Empresa",
            "O=Otra Empresa, O=Microsoft Corporation",
            // Un campo con dos valores.
            "CN=x, O=Microsoft Corporation + CN=y",
            // La clave con otra forma.
            "CN=x, o=Microsoft Corporation",
            "CN=x, OID.2.5.4.10=Microsoft Corporation",
            "CN=x, XO=Microsoft Corporation",
            // Vacío.
            "",
            "   ",
        ] {
            let error = signature("Valid", Some(subject))
                .signed_by(MICROSOFT)
                .expect_err(subject);
            assert!(
                error.contains("no es de `Microsoft Corporation`"),
                "{error}"
            );
        }

        // Válida, pero sin certificado.
        let error = signature("Valid", None).signed_by(MICROSOFT).unwrap_err();
        assert!(error.contains("no lleva certificado"), "{error}");
    }

    #[test]
    fn un_nombre_de_certificado_que_no_se_entiende_no_pasa() {
        for subject in [
            // Un campo sin `=`.
            "Microsoft Corporation",
            "O=Microsoft Corporation, suelto",
            // Comillas sin cerrar, o con texto detrás de las de cierre.
            "O=\"Microsoft Corporation",
            "CN=\"x, O=Microsoft Corporation",
            "O=\"Microsoft Corporation\"x",
            "O=\"Microsoft\" Corporation, C=US",
            // Comillas en medio de un valor que no va entre comillas.
            "O=Microsoft \"Corporation\"",
            // Una clave vacía.
            "=Microsoft Corporation",
            "O=Microsoft Corporation, =x",
        ] {
            let error = signature("Valid", Some(subject))
                .signed_by(MICROSOFT)
                .expect_err(subject);
            assert!(error.contains("no se entiende el nombre"), "{error}");
        }
    }

    #[test]
    fn las_organizaciones_se_leen_como_las_escribe_net() {
        let read = |subject: &str| organizations(subject).unwrap();

        assert_eq!(read(MICROSOFT_SUBJECT), [MICROSOFT]);
        // Un valor con coma va entre comillas, y las comillas de dentro,
        // repetidas.
        assert_eq!(read("CN=x, O=\"Empresa, S.L.\", C=ES"), ["Empresa, S.L."]);
        assert_eq!(
            read("O=\"La \"\"buena\"\" empresa\", C=ES"),
            ["La \"buena\" empresa"]
        );
        assert_eq!(read("O=\"\""), [""]);
        // Sin espacios, con espacios de más y con la organización al final.
        assert_eq!(read("CN=x,O=Uno,C=US"), ["Uno"]);
        assert_eq!(read("  CN=x ,  O = Uno  , C=US  "), ["Uno"]);
        assert_eq!(read("C=US, O=Uno"), ["Uno"]);
        assert_eq!(read("O=Uno, O=Dos"), ["Uno", "Dos"]);
        // Sin organización.
        assert!(read("CN=x, C=US").is_empty());
        assert!(read("").is_empty());
        // Un valor con `=` dentro.
        assert_eq!(read("CN=a=b, O=Uno"), ["Uno"]);
    }

    #[test]
    fn una_salida_rara_de_la_firma_es_un_error_y_se_muestra() {
        for output in [
            // Nada, o algo que no es JSON.
            "",
            "\r\n",
            "Valid",
            "status: Valid",
            "Get-AuthenticodeSignature: no se ha encontrado el archivo",
            // JSON con otra forma.
            "null",
            "[]",
            "\"Valid\"",
            "[{\"status\":\"Valid\",\"subject\":null}]",
            "{}",
            // Falta un campo, sobra otro o el tipo es otro.
            "{\"status\":\"Valid\"}",
            "{\"subject\":\"O=Microsoft Corporation\"}",
            "{\"status\":\"Valid\",\"subject\":null,\"otro\":1}",
            "{\"status\":0,\"subject\":null}",
            "{\"status\":null,\"subject\":null}",
            "{\"status\":\"Valid\",\"subject\":7}",
            "{\"status\":\"Valid\",\"subject\":[\"O=Microsoft Corporation\"]}",
            "{\"Status\":\"Valid\",\"Subject\":null}",
            // Algo delante o detrás del objeto.
            "aviso\n{\"status\":\"Valid\",\"subject\":null}",
            "{\"status\":\"Valid\",\"subject\":null}\n{\"status\":\"Valid\",\"subject\":null}",
            "{\"status\":\"Valid\",\"subject\":null} y más",
            "\u{feff}{\"status\":\"Valid\",\"subject\":null}",
            // Cortada.
            "{\"status\":\"Valid\",\"subject\":\"CN=Microsoft",
        ] {
            let error = Signature::parse(output).expect_err(output);
            assert!(error.contains("no se entiende"), "{error}");
        }

        // Lo que no se ve sale a la vista, y una salida larga, recortada.
        let error = Signature::parse("\u{feff}x\ty").unwrap_err();
        assert!(error.contains("`\\u{feff}x\\ty`"), "{error}");
        let error = Signature::parse(&"x".repeat(5000)).unwrap_err();
        assert!(error.len() < 600, "{}", error.len());
        assert!(error.contains('…'), "{error}");
    }

    #[test]
    fn un_campo_repetido_en_la_salida_de_la_firma_es_un_error() {
        // Con dos `status`, no se sabe cuál miraría otro lector.
        let output = "{\"status\":\"HashMismatch\",\"status\":\"Valid\",\"subject\":null}";

        assert!(Signature::parse(output).is_err());
    }

    // ---------------------------------------------------------------
    // La lista de entradas
    // ---------------------------------------------------------------

    #[test]
    fn la_lista_de_entradas_se_lee_tal_como_esta_escrita() {
        assert_eq!(
            parse_entries("[\"_rels/.rels\",\"inc/conpty.h\",\"[Content_Types].xml\"]\r\n"),
            Ok(vec![
                "_rels/.rels".to_owned(),
                "inc/conpty.h".to_owned(),
                "[Content_Types].xml".to_owned(),
            ])
        );
        assert_eq!(parse_entries("[]"), Ok(Vec::new()));
        // Los nombres no se tocan: ni se recortan ni se normalizan. Lo que no
        // es ASCII llega escapado.
        assert_eq!(
            parse_entries("[\" a \",\"../b\",\"c\\\\d\",\"a\\u00f1o/\",\"\"]"),
            Ok(vec![
                " a ".to_owned(),
                "../b".to_owned(),
                "c\\d".to_owned(),
                "año/".to_owned(),
                String::new(),
            ])
        );
    }

    #[test]
    fn una_lista_de_entradas_rara_es_un_error() {
        for output in [
            "",
            "null",
            "{}",
            // Una sola entrada sin su lista.
            "\"inc/conpty.h\"",
            "inc/conpty.h",
            // Algo que no es una cadena.
            "[1]",
            "[null]",
            "[[\"a\"]]",
            "[{\"FullName\":\"a\"}]",
            // Algo delante o detrás, o cortada.
            "aviso\n[\"a\"]",
            "[\"a\"] [\"b\"]",
            "[\"a\",",
        ] {
            let error = parse_entries(output).expect_err(output);
            assert!(error.contains("no se entiende la lista"), "{error}");
        }
    }

    // ---------------------------------------------------------------
    // Los nombres de las entradas y de los destinos
    // ---------------------------------------------------------------

    #[test]
    fn los_nombres_de_entrada_normales_se_admiten() {
        for name in [
            "conpty.dll",
            "runtimes/win-x64/native/conpty.dll",
            "build/native/runtimes/x64/OpenConsole.exe",
            "ghostty-vt-1.0.2-x86_64-windows-gnu/",
            "ghostty-vt-1.0.2-x86_64-windows-gnu/include/ghostty/vt/key/",
            "ghostty-vt-1.0.2-x86_64-windows-gnu/include/ghostty/vt.h",
            "_rels/.rels",
            ".signature.p7s",
            "[Content_Types].xml",
            "package/services/metadata/core-properties/393ee48789334982981a8c02baacb53e.psmdcp",
            "nombre con espacios/y ñ.txt",
            "a..b/c...d",
            "..a/b..",
            "a\\b",
            "a//b",
        ] {
            assert_eq!(entry_problem(name), None, "{name}");
        }
    }

    #[test]
    fn una_entrada_que_sube_es_absoluta_o_lleva_unidad_se_rechaza() {
        for name in [
            // Sube.
            "..",
            "../fuera.dll",
            "a/../../fuera.dll",
            "a/..",
            "a/../b",
            "..\\fuera.dll",
            "a\\..\\..\\fuera.dll",
            "a/..\\b",
            // Windows puede leerlo como `..`.
            ". ./fuera.dll",
            ".. /fuera.dll",
            "a/.../b",
            "a/ /b",
            "./a",
            "a/.",
            // Absoluta.
            "/etc/passwd",
            "/conpty.dll",
            "\\Windows\\System32\\conpty.dll",
            "\\\\servidor\\recurso\\conpty.dll",
            "//servidor/recurso/conpty.dll",
            // Con unidad, o con un flujo alternativo.
            "C:/Windows/conpty.dll",
            "C:\\Windows\\conpty.dll",
            "C:conpty.dll",
            "c:",
            "conpty.dll:oculto",
            "a/b:c",
            // Sin nombre, o con caracteres de control.
            "",
            "a\0b",
            "a\nb",
            "a\u{1b}[31m",
        ] {
            assert!(entry_problem(name).is_some(), "{name:?}");
        }
    }

    #[test]
    fn un_destino_es_una_ruta_relativa_con_barras_normales() {
        for to in [
            "conpty.dll",
            "OpenConsole.exe",
            "bin/ghostty-vt.dll",
            "include/ghostty/vt/key/encoder.h",
            "Microsoft.Windows.Console.ConPTY.nuspec",
        ] {
            assert_eq!(destination_problem(to), None, "{to}");
        }
        for to in [
            "",
            "/conpty.dll",
            "../conpty.dll",
            "bin/../../conpty.dll",
            "C:/conpty.dll",
            "bin\\ghostty-vt.dll",
            "bin//ghostty-vt.dll",
            "bin/",
            "\\\\servidor\\recurso",
        ] {
            assert!(destination_problem(to).is_some(), "{to:?}");
        }
    }

    // ---------------------------------------------------------------
    // La descarga
    // ---------------------------------------------------------------

    #[test]
    fn solo_se_piden_direcciones_https_de_los_dos_hosts() {
        for url in [
            "https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/1.25.261109001/microsoft.windows.console.conpty.1.25.261109001.nupkg",
            "https://release.files.ghostty.org/libghostty-vt/1.0.2/ghostty-vt-1.0.2-x86_64-windows-gnu.zip",
            "https://api.nuget.org/a",
            "https://api.nuget.org/@a/b-c/-/b-c-1.0.0.tgz",
        ] {
            assert_eq!(allowed_url(url), Ok(()), "{url}");
        }
    }

    #[test]
    fn otro_protocolo_se_rechaza() {
        for url in [
            "http://api.nuget.org/a.nupkg",
            "ftp://api.nuget.org/a.nupkg",
            "file:///C:/a.nupkg",
            "file://api.nuget.org/a.nupkg",
            // El protocolo tiene que ir escrito tal cual.
            "HTTPS://api.nuget.org/a.nupkg",
            "Https://api.nuget.org/a.nupkg",
            " https://api.nuget.org/a.nupkg",
            "https:/api.nuget.org/a.nupkg",
            "https:api.nuget.org/a.nupkg",
            "//api.nuget.org/a.nupkg",
            "api.nuget.org/a.nupkg",
            "",
        ] {
            let error = allowed_url(url).expect_err(url);
            assert!(error.contains("solo se descarga por HTTPS"), "{error}");
        }
    }

    #[test]
    fn otro_host_se_rechaza() {
        for url in [
            "https://example.com/a.nupkg",
            "https://nuget.org/a.nupkg",
            "https://www.nuget.org/a.nupkg",
            "https://ghostty.org/a.zip",
            "https://files.ghostty.org/a.zip",
            // Parecidos al bueno.
            "https://api.nuget.org.example.com/a.nupkg",
            "https://xapi.nuget.org/a.nupkg",
            "https://API.NUGET.ORG/a.nupkg",
            "https://api.nuget.org./a.nupkg",
            // Con usuario, con puerto, o con el bueno donde no manda.
            "https://api.nuget.org@example.com/a.nupkg",
            "https://usuario@api.nuget.org/a.nupkg",
            "https://api.nuget.org:443/a.nupkg",
            "https://api.nuget.org:8443/a.nupkg",
            "https://example.com/api.nuget.org/a.nupkg",
            "https://api.nuget.org\\@example.com/a.nupkg",
            "https://127.0.0.1/a.nupkg",
            "https://localhost/a.nupkg",
            "https:///a.nupkg",
        ] {
            let error = allowed_url(url).expect_err(url);
            assert!(error.contains("solo se descarga de"), "{error}");
            assert!(error.contains("`api.nuget.org`"), "{error}");
            assert!(error.contains("`release.files.ghostty.org`"), "{error}");
        }
    }

    #[test]
    fn una_ruta_rara_se_rechaza() {
        for url in [
            // Sin ruta, o con un tramo vacío o de puntos.
            "https://api.nuget.org",
            "https://api.nuget.org/",
            "https://api.nuget.org/a/",
            "https://api.nuget.org//a.nupkg",
            "https://api.nuget.org/../a.nupkg",
            "https://api.nuget.org/a/../../b.nupkg",
            "https://api.nuget.org/./a.nupkg",
            "https://api.nuget.org/a/.../b",
            // Consulta, fragmento, escapes y otros caracteres.
            "https://api.nuget.org/a.nupkg?x=1",
            "https://api.nuget.org/a.nupkg#x",
            "https://api.nuget.org/a%2e%2e/b",
            "https://api.nuget.org/a b",
            "https://api.nuget.org/a\\b",
            "https://api.nuget.org/a@b",
            "https://api.nuget.org/@",
            "https://api.nuget.org/@/a",
            "https://api.nuget.org/@../a",
            "https://api.nuget.org/@@a/b",
            "https://api.nuget.org/@a@b/c",
            "https://api.nuget.org/a:b",
            "https://api.nuget.org/añ",
            "https://api.nuget.org/a\nb",
            "https://api.nuget.org/a\tb",
        ] {
            assert!(allowed_url(url).is_err(), "{url:?}");
        }
        // Lo que no se ve, a la vista.
        let error = allowed_url("https://api.nuget.org/a\nb").unwrap_err();
        assert!(error.contains("a\\nb"), "{error}");
    }

    #[test]
    fn con_otros_hosts_se_admiten_solo_esos() {
        let zig = "https://ziglang.org/download/0.17.0/zig-x86_64-linux-0.17.0.tar.xz";
        let source = "https://github.com/ghostty-org/ghostty.git";
        assert_eq!(allowed_url_in(zig, &["ziglang.org"]), Ok(()));
        assert_eq!(allowed_url_in(source, &["github.com"]), Ok(()));
        // Los de `fetch-native` no admiten estos, ni estos a aquellos.
        for (url, hosts) in [
            (zig, &HOSTS[..]),
            (source, &HOSTS[..]),
            (zig, &["github.com"][..]),
            (
                "https://api.nuget.org/v3-flatcontainer/a.nupkg",
                &["ziglang.org"][..],
            ),
            (
                "https://www.ziglang.org/download/a.tar.xz",
                &["ziglang.org"],
            ),
            ("https://ziglang.org.example.com/a.tar.xz", &["ziglang.org"]),
        ] {
            let error = allowed_url_in(url, hosts).expect_err(url);
            assert!(error.contains("solo se descarga de"), "{error}");
        }
        // Con un solo host, el mensaje lo nombra a él solo.
        let error = allowed_url_in("https://example.com/a", &["ziglang.org"]).unwrap_err();
        assert!(
            error.ends_with("solo se descarga de `ziglang.org`"),
            "{error}"
        );
        // Las demás reglas son las mismas.
        for url in [
            "http://ziglang.org/download/a.tar.xz",
            "https://ziglang.org/download/../a.tar.xz",
            "https://ziglang.org/download/a.tar.xz?x=1",
            "https://ziglang.org:443/download/a.tar.xz",
        ] {
            assert!(allowed_url_in(url, &["ziglang.org"]).is_err(), "{url}");
        }
        // Y la descarga de verdad no lanza `curl` para una que no se admite:
        // el error sería otro.
        let error =
            curl_download("https://example.com/a.tar.xz", 10, &["ziglang.org"]).unwrap_err();
        assert!(error.starts_with("no se pide `"), "{error}");
    }

    #[test]
    fn el_descargador_de_verdad_no_lanza_nada_para_una_direccion_no_admitida() {
        // Si llegara a lanzar `curl`, el error sería otro: el de `curl` o el
        // de no encontrarlo.
        for url in [
            "http://api.nuget.org/a.nupkg",
            "https://example.com/a.nupkg",
            "https://api.nuget.org/a.nupkg?x=1",
        ] {
            let error = SystemTools.download(url, 10).unwrap_err();
            assert!(error.starts_with("no se pide `"), "{error}");
        }
    }

    /// `true` si `args` lleva `flag` seguido de `value`.
    fn has_pair(args: &[String], flag: &str, value: &str) -> bool {
        args.windows(2)
            .any(|pair| pair[0] == flag && pair[1] == value)
    }

    #[test]
    fn curl_se_lanza_solo_con_https_sin_redirecciones_y_con_limite() {
        let url = "https://api.nuget.org/a.nupkg";
        let args = curl_arguments(url, 1_763_943);

        // El primero: solo ahí vale para que no lea la configuración.
        assert_eq!(args[0], "--disable");
        assert!(has_pair(&args, "--proto", "=https"), "{args:?}");
        assert!(has_pair(&args, "--proto-redir", "=https"), "{args:?}");
        assert!(has_pair(&args, "--max-redirs", "0"), "{args:?}");
        assert!(has_pair(&args, "--max-filesize", "1763943"), "{args:?}");
        assert!(has_pair(&args, "--output", "-"), "{args:?}");
        assert!(has_pair(&args, "--url", url), "{args:?}");
        assert!(args.contains(&"--fail".to_owned()), "{args:?}");
        // Ni TLS 1.0 ni 1.1.
        assert!(args.contains(&"--tlsv1.2".to_owned()), "{args:?}");
        // La dirección va una vez, como argumento propio y al final.
        assert_eq!(args.iter().filter(|arg| arg.contains("nuget")).count(), 1);
        assert_eq!(args.last().map(String::as_str), Some(url));
        // Nada que siga redirecciones, afloje TLS, reintente, lea otra
        // configuración o mande algo.
        for forbidden in [
            "--location",
            "-L",
            "--location-trusted",
            "--insecure",
            "-k",
            "--retry",
            "--config",
            "-K",
            "--proxy",
            "--proxy-insecure",
            "--data",
            "-d",
            "--upload-file",
            "-T",
            "--user",
            "-u",
            "--header",
            "-H",
            "--cookie",
            "--netrc",
            "--remote-name",
            "-O",
            "--doh-url",
            "--path-as-is",
        ] {
            assert!(!args.iter().any(|arg| arg == forbidden), "{forbidden}");
        }
    }

    #[test]
    fn lo_descargado_no_pasa_del_limite() {
        let data = b"0123456789";

        // Menos que el límite y justo el límite, enteros.
        assert_eq!(read_limited(Cursor::new(data), 11), Ok(data.to_vec()));
        assert_eq!(read_limited(Cursor::new(data), 10), Ok(data.to_vec()));
        assert_eq!(read_limited(Cursor::new(b""), 0), Ok(Vec::new()));
        // Un byte de más ya es un error.
        for limit in [9, 1, 0] {
            let error = read_limited(Cursor::new(data), limit).unwrap_err();
            assert!(error.contains(&format!("más de {limit} bytes")), "{error}");
        }
        // Una fuente que no se acaba nunca: se deja de leer enseguida.
        let error = read_limited(std::io::repeat(7), 1000).unwrap_err();
        assert!(error.contains("más de 1000 bytes"), "{error}");
        // Sin desbordarse con el límite más grande.
        assert_eq!(read_limited(Cursor::new(data), u64::MAX), Ok(data.to_vec()));
    }

    /// La dirección que se pide en los tests de `received`. No se pide nunca.
    const URL: &str = "https://api.nuget.org/a.nupkg";

    /// Un programa de mentira: acaba como se le dice, o no deja que se le
    /// espere si `status` es `None`, y apunta lo que se le pide.
    struct FakeTransfer {
        status: Option<ExitStatus>,
        calls: Vec<&'static str>,
    }

    impl FakeTransfer {
        fn ending(status: Option<ExitStatus>) -> Self {
            Self {
                status,
                calls: Vec::new(),
            }
        }
    }

    impl Transfer for FakeTransfer {
        fn kill(&mut self) -> io::Result<()> {
            self.calls.push("kill");
            Ok(())
        }

        fn wait(&mut self) -> io::Result<ExitStatus> {
            self.calls.push("wait");
            self.status
                .ok_or_else(|| io::Error::other("no se deja esperar"))
        }
    }

    /// Cómo acaba un programa que acaba bien.
    fn success() -> ExitStatus {
        ExitStatus::default()
    }

    /// Cómo acaba un programa que acaba mal. No se puede fabricar igual en
    /// todos los sistemas, así que se le pide a cargo, con una opción que no
    /// tiene.
    fn failure() -> ExitStatus {
        let status = Command::new(cargo())
            .arg("--una-opcion-que-no-existe")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success(), "{status}");
        status
    }

    #[test]
    fn lo_que_llega_entero_de_un_programa_que_acaba_bien_se_acepta() {
        assert!(success().success());
        let data = b"0123456789";
        let mut transfer = FakeTransfer::ending(Some(success()));

        let bytes = received(Some(Cursor::new(data)), 10, URL, &mut transfer);

        assert_eq!(bytes, Ok(data.to_vec()));
        // Se esperó a que acabara, sin cortarlo.
        assert_eq!(transfer.calls, ["wait"]);
    }

    #[test]
    fn si_el_programa_acaba_mal_lo_que_escribio_no_vale_aunque_parezca_entero() {
        let failure = failure();
        // Entero, vacío o a medias: da igual lo que haya escrito.
        for data in [&b"0123456789"[..], b"", b"01234"] {
            let mut transfer = FakeTransfer::ending(Some(failure));

            let error = received(Some(Cursor::new(data)), 10, URL, &mut transfer).unwrap_err();

            let expected = format!("`curl` falló al pedir {URL} ({failure})");
            assert!(error.contains(&expected), "{error}");
            assert_eq!(transfer.calls, ["wait"]);
        }
    }

    #[test]
    fn si_llega_un_byte_de_mas_se_corta_el_programa_sin_esperar_a_que_acabe_de_escribir() {
        // Aunque el programa fuera a acabar bien. La primera fuente no se
        // acaba nunca: se deja de leer en el byte de más.
        let mut transfer = FakeTransfer::ending(Some(success()));
        let error = received(Some(io::repeat(7)), 1000, URL, &mut transfer).unwrap_err();
        assert!(error.contains("más de 1000 bytes"), "{error}");
        assert!(error.contains(&format!("(al pedir {URL})")), "{error}");
        // Primero se le corta, para que no siga descargando, y después se le
        // espera, para no dejar el proceso sin recoger.
        assert_eq!(transfer.calls, ["kill", "wait"]);

        let mut transfer = FakeTransfer::ending(Some(success()));
        let error = received(Some(Cursor::new(b"01234567890")), 10, URL, &mut transfer);
        assert!(error.unwrap_err().contains("más de 10 bytes"));
        assert_eq!(transfer.calls, ["kill", "wait"]);
    }

    #[test]
    fn sin_salida_que_leer_se_corta_el_programa() {
        let mut transfer = FakeTransfer::ending(Some(success()));

        let error = received(None::<Cursor<&[u8]>>, 10, URL, &mut transfer).unwrap_err();

        assert!(
            error.contains("no se pudo leer la salida de `curl`"),
            "{error}"
        );
        assert_eq!(transfer.calls, ["kill", "wait"]);
    }

    #[test]
    fn si_no_se_puede_esperar_al_programa_lo_que_escribio_no_vale() {
        let mut transfer = FakeTransfer::ending(None);

        let error = received(Some(Cursor::new(b"0123456789")), 10, URL, &mut transfer).unwrap_err();

        assert!(error.contains("no se pudo esperar a `curl`"), "{error}");
        assert!(error.contains("no se deja esperar"), "{error}");
    }

    #[test]
    fn lo_que_escribe_un_programa_de_verdad_se_lee_y_se_mira_como_acaba() {
        // El mismo tipo de proceso que lanza `download`, con cargo en el
        // sitio de `curl`: ni red ni descarga.
        let spawn = |argument: &str| {
            Command::new(cargo())
                .arg(argument)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        };

        // Acaba bien y escribe menos que el tope.
        let mut child = spawn("--version");
        let output = child.stdout.take();
        let bytes = received(output, 10_000, URL, &mut child).unwrap();
        assert!(
            bytes.starts_with(b"cargo "),
            "{}",
            String::from_utf8_lossy(&bytes)
        );

        // Escribe más que el tope.
        let mut child = spawn("--version");
        let output = child.stdout.take();
        let error = received(output, 3, URL, &mut child).unwrap_err();
        assert!(error.contains("más de 3 bytes"), "{error}");

        // Acaba mal.
        let mut child = spawn("--una-opcion-que-no-existe");
        let output = child.stdout.take();
        let error = received(output, 10_000, URL, &mut child).unwrap_err();
        assert!(error.contains("`curl` falló al pedir"), "{error}");
    }

    // ---------------------------------------------------------------
    // Los guiones de PowerShell
    // ---------------------------------------------------------------

    const SCRIPTS: [&str; 3] = [LIST_SCRIPT, EXTRACT_SCRIPT, SIGNATURE_SCRIPT];

    #[test]
    fn las_rutas_van_a_powershell_en_variables_de_entorno_y_no_en_el_guion() {
        // Una ruta con todo lo que rompería un guion si se pegara dentro.
        let path = OsStr::new("C:\\carpeta rara\\'; Remove-Item x; '\\$(calc) `\"a\".zip");
        let command = powershell_command(LIST_SCRIPT, &[(ARCHIVE_VARIABLE, path)]);

        assert_eq!(command.get_program(), "pwsh");
        // Los argumentos son siempre los mismos, con el guion tal cual.
        let args: Vec<&OsStr> = command.get_args().collect();
        assert_eq!(
            args,
            [
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                LIST_SCRIPT
            ]
        );
        // La ruta va entera en su variable.
        let variables: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
        assert!(
            variables.contains(&(OsStr::new("TG_NATIVE_ARCHIVE"), Some(path))),
            "{variables:?}"
        );
        assert_eq!(variables.len(), 2, "{variables:?}");
    }

    #[test]
    fn los_guiones_leen_sus_datos_del_entorno_y_no_llevan_comillas_dobles() {
        assert!(LIST_SCRIPT.contains("$env:TG_NATIVE_ARCHIVE"));
        assert!(EXTRACT_SCRIPT.contains("$env:TG_NATIVE_ARCHIVE"));
        assert!(EXTRACT_SCRIPT.contains("$env:TG_NATIVE_ROOT"));
        assert!(EXTRACT_SCRIPT.contains("$env:TG_NATIVE_PLAN"));
        assert!(SIGNATURE_SCRIPT.contains("$env:TG_NATIVE_FILE"));
        for script in SCRIPTS {
            // Con comillas dobles o barras invertidas, el guion podría no
            // llegar entero a `pwsh` en Windows; y dentro de unas comillas
            // dobles PowerShell sustituye variables.
            assert!(!script.contains('"'), "{script}");
            assert!(!script.contains('\\'), "{script}");
            assert!(!script.contains('\n'), "{script}");
            assert!(script.is_ascii(), "{script}");
            // Un error para el guion en vez de seguir con lo que haya.
            assert!(script.starts_with("$ErrorActionPreference = 'Stop'; "));
        }
    }

    #[test]
    fn los_guiones_no_ejecutan_ni_descargan_nada() {
        for script in SCRIPTS {
            let lowercase = script.to_ascii_lowercase();
            for forbidden in [
                // Ejecutar.
                "start-process",
                "invoke-expression",
                "iex ",
                "invoke-item",
                "invoke-command",
                "start-job",
                "& ",
                ".invoke(",
                "diagnostics",
                "import-module",
                ". $",
                // Descargar.
                "invoke-webrequest",
                "invoke-restmethod",
                "webclient",
                "http",
                // Descomprimir entero, que es donde un nombre con `..`
                // decide dónde se escribe.
                "extracttodirectory",
                "expand-archive",
                // Borrar o cambiar ajustes.
                "remove-item",
                "set-executionpolicy",
            ] {
                assert!(!lowercase.contains(forbidden), "{forbidden}: {script}");
            }
        }
        // Los únicos programas que se lanzan.
        assert_eq!(CURL, "curl");
        assert_eq!(POWERSHELL, "pwsh");
        // La firma se lee; el archivo no se abre de otra forma.
        assert!(SIGNATURE_SCRIPT.contains("Get-AuthenticodeSignature -LiteralPath"));
        // Las entradas se sacan una a una, sin sobrescribir.
        assert!(EXTRACT_SCRIPT.contains("::ExtractToFile($found[0], $to, $false)"));
    }

    #[test]
    fn el_extractor_de_verdad_rechaza_un_destino_que_sale_de_la_carpeta() {
        let folder = TempFolder::new("native-tools-destino");
        for to in [
            "../fuera.txt",
            "/fuera.txt",
            "C:/fuera.txt",
            "sub\\fuera.txt",
        ] {
            let plan = [Extraction {
                entry: "a.txt".to_owned(),
                to: to.to_owned(),
            }];

            // Falla antes de lanzar `pwsh`: el archivo comprimido ni existe.
            let error = SystemTools
                .extract(&folder.path().join("no-existe.zip"), folder.path(), &plan)
                .unwrap_err();

            assert!(error.contains("el destino"), "{error}");
        }
    }

    // ---------------------------------------------------------------
    // Con PowerShell de verdad. Solo en Windows, que es donde
    // `fetch-native` descarga algo: en los demás sistemas estos tests no
    // comprueban nada.
    // ---------------------------------------------------------------

    /// CRC-32 de `data`, el de los zip.
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn u16_le(value: usize) -> [u8; 2] {
        u16::try_from(value).unwrap().to_le_bytes()
    }

    fn u32_le(value: usize) -> [u8; 4] {
        u32::try_from(value).unwrap().to_le_bytes()
    }

    /// Lo que comparten la cabecera local de una entrada de un zip y la de
    /// su directorio: versión necesaria (2.0), nombres en UTF-8 (bit 11), sin
    /// comprimir, hora y fecha (1980-01-01), CRC, los dos tamaños y las
    /// longitudes del nombre y del campo extra.
    fn zip_header(name: &str, data: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&u16_le(20));
        bytes.extend_from_slice(&u16_le(0x0800));
        bytes.extend_from_slice(&u16_le(0));
        bytes.extend_from_slice(&u16_le(0));
        bytes.extend_from_slice(&u16_le(0x21));
        bytes.extend_from_slice(&crc32(data).to_le_bytes());
        bytes.extend_from_slice(&u32_le(data.len()));
        bytes.extend_from_slice(&u32_le(data.len()));
        bytes.extend_from_slice(&u16_le(name.len()));
        bytes.extend_from_slice(&u16_le(0));
        bytes
    }

    /// Un zip escrito a mano con las entradas dadas, sin comprimir. Así un
    /// test puede meter nombres que ninguna herramienta escribiría, como
    /// `../fuera.txt`, o el mismo nombre dos veces.
    fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = Vec::new();
        let mut directory = Vec::new();
        for (name, data) in entries {
            let offset = zip.len();
            zip.extend_from_slice(b"PK\x03\x04");
            zip.extend_from_slice(&zip_header(name, data));
            zip.extend_from_slice(name.as_bytes());
            zip.extend_from_slice(data);

            directory.extend_from_slice(b"PK\x01\x02");
            directory.extend_from_slice(&u16_le(20));
            directory.extend_from_slice(&zip_header(name, data));
            // Comentario, disco, atributos internos y externos, y dónde
            // empieza la entrada.
            directory.extend_from_slice(&u16_le(0));
            directory.extend_from_slice(&u16_le(0));
            directory.extend_from_slice(&u16_le(0));
            directory.extend_from_slice(&u32_le(0));
            directory.extend_from_slice(&u32_le(offset));
            directory.extend_from_slice(name.as_bytes());
        }
        let directory_offset = zip.len();
        zip.extend_from_slice(&directory);
        // El final: disco, disco del directorio, entradas en este disco y en
        // total, tamaño del directorio, dónde empieza y comentario.
        zip.extend_from_slice(b"PK\x05\x06");
        zip.extend_from_slice(&u16_le(0));
        zip.extend_from_slice(&u16_le(0));
        zip.extend_from_slice(&u16_le(entries.len()));
        zip.extend_from_slice(&u16_le(entries.len()));
        zip.extend_from_slice(&u32_le(directory.len()));
        zip.extend_from_slice(&u32_le(directory_offset));
        zip.extend_from_slice(&u16_le(0));
        zip
    }

    /// Los archivos que hay bajo `folder`, con `/`, ordenados.
    fn files_under(folder: &Path) -> Vec<String> {
        fn walk(folder: &Path, prefix: &str, found: &mut Vec<String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), found);
                } else {
                    found.push(name);
                }
            }
        }
        let mut found = Vec::new();
        walk(folder, "", &mut found);
        found.sort();
        found
    }

    #[test]
    fn el_crc_de_los_zip_de_prueba_es_el_de_la_norma() {
        // El valor de comprobación del CRC-32 de los zip.
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn pwsh_real_lista_todas_las_entradas_y_saca_solo_las_que_se_nombran() {
        if !cfg!(windows) {
            return;
        }
        let folder = TempFolder::new("native-tools-zip");
        // La carpeta de destino va dos niveles más adentro, para ver que
        // nada se escribe fuera de ella.
        let root = folder.path().join("dentro").join("destino");
        fs::create_dir_all(root.join("sub")).unwrap();
        let archive = folder.path().join("prueba con espacios y 'comillas'.zip");
        let entries: [(&str, &[u8]); 7] = [
            ("carpeta/", b""),
            ("carpeta/uno.txt", b"uno"),
            ("dos.bin", &[0, 1, 2, 255, 254]),
            ("../fuera.txt", b"fuera"),
            ("/absoluta.txt", b"absoluta"),
            ("año/ñu.txt", b"letras"),
            ("no-pedida.txt", b"no pedida"),
        ];
        fs::write(&archive, stored_zip(&entries)).unwrap();

        // Los nombres llegan tal como están escritos, también los malos, que
        // es lo que deja rechazarlos.
        assert_eq!(
            SystemTools.entries(&archive).unwrap(),
            entries.map(|(name, _)| name)
        );

        let plan = [
            Extraction {
                entry: "carpeta/uno.txt".to_owned(),
                to: "sub/primero.txt".to_owned(),
            },
            Extraction {
                entry: "dos.bin".to_owned(),
                to: "dos.bin".to_owned(),
            },
            Extraction {
                entry: "año/ñu.txt".to_owned(),
                to: "letras.txt".to_owned(),
            },
        ];
        SystemTools.extract(&archive, &root, &plan).unwrap();

        assert_eq!(
            files_under(folder.path()),
            [
                "dentro/destino/dos.bin",
                "dentro/destino/letras.txt",
                "dentro/destino/sub/primero.txt",
                "prueba con espacios y 'comillas'.zip",
            ]
        );
        assert_eq!(fs::read(root.join("sub/primero.txt")).unwrap(), b"uno");
        assert_eq!(fs::read(root.join("dos.bin")).unwrap(), [0, 1, 2, 255, 254]);
        assert_eq!(fs::read(root.join("letras.txt")).unwrap(), b"letras");

        // No sobrescribe lo que ya hay.
        let error = SystemTools
            .extract(&archive, &root, &plan[1..2])
            .unwrap_err();
        assert!(error.contains("falló al sacar los archivos"), "{error}");
        assert_eq!(fs::read(root.join("dos.bin")).unwrap(), [0, 1, 2, 255, 254]);
    }

    #[test]
    fn pwsh_real_una_entrada_que_falta_o_se_repite_no_se_saca() {
        if !cfg!(windows) {
            return;
        }
        let folder = TempFolder::new("native-tools-repetida");
        let archive = folder.path().join("prueba.zip");
        let entries: [(&str, &[u8]); 3] = [
            ("a.txt", b"primera"),
            ("a.txt", b"segunda"),
            ("b.txt", b"b"),
        ];
        fs::write(&archive, stored_zip(&entries)).unwrap();
        let root = folder.path().join("destino");
        fs::create_dir_all(&root).unwrap();

        assert_eq!(
            SystemTools.entries(&archive).unwrap(),
            ["a.txt", "a.txt", "b.txt"]
        );
        // Repetida, ausente, con otras mayúsculas (la repetida y la que está
        // una sola vez) y con una barra de más.
        for entry in ["a.txt", "no-esta.txt", "A.TXT", "B.TXT", "b.txt/"] {
            let plan = [Extraction {
                entry: entry.to_owned(),
                to: "salida.txt".to_owned(),
            }];

            let error = SystemTools.extract(&archive, &root, &plan).unwrap_err();

            assert!(error.contains("no hay exactamente una entrada"), "{error}");
        }
        assert!(files_under(&root).is_empty());
    }

    #[test]
    fn pwsh_real_un_archivo_que_no_es_un_zip_falla() {
        if !cfg!(windows) {
            return;
        }
        let folder = TempFolder::new("native-tools-no-zip");
        let archive = folder.path().join("no-es.zip");
        fs::write(&archive, b"esto no es un zip").unwrap();

        let error = SystemTools.entries(&archive).unwrap_err();
        assert!(error.contains("falló al listar"), "{error}");

        let error = SystemTools
            .entries(&folder.path().join("no-existe.zip"))
            .unwrap_err();
        assert!(error.contains("falló al listar"), "{error}");
    }

    #[test]
    fn pwsh_real_un_archivo_sin_firma_no_pasa_por_firmado() {
        if !cfg!(windows) {
            return;
        }
        let folder = TempFolder::new("native-tools-firma");
        let file = folder.path().join("sin firma.exe");
        fs::write(&file, b"hola").unwrap();

        let found = SystemTools.signature(&file).unwrap();

        assert_ne!(found.status, "Valid");
        assert_eq!(found.subject, None);
        assert!(found.signed_by(MICROSOFT).is_err());

        // Un archivo que no está es un error, no una firma.
        let error = SystemTools
            .signature(&folder.path().join("no-existe.exe"))
            .unwrap_err();
        assert!(error.contains("falló al leer la firma"), "{error}");
    }
}
