//! Matriz rol -> ruta. Es el ÚNICO lugar donde se decide quién puede qué.
//!
//! Para agregar un endpoint o un rol, se toca solo esta tabla.
//! Lo que no esté en la tabla se niega (deny by default).

pub const LECTOR: &str = "lector";
pub const ORGANIZADOR: &str = "organizador";

/// (método HTTP, ruta exacta, roles que la pueden usar)
const MATRIZ: &[(&str, &str, &[&str])] = &[
    ("GET", "/artistas", &[LECTOR, ORGANIZADOR]),
    ("POST", "/artistas", &[ORGANIZADOR]),
];

/// Roles que puede usar (método, ruta). `None` si la ruta no está en la tabla.
pub fn roles_requeridos(metodo: &str, ruta: &str) -> Option<&'static [&'static str]> {
    MATRIZ
        .iter()
        .find(|(m, r, _)| m.eq_ignore_ascii_case(metodo) && *r == ruta)
        .map(|(_, _, roles)| *roles)
}

/// ¿Alguno de los roles del token alcanza para (método, ruta)?
pub fn autorizado(metodo: &str, ruta: &str, roles_del_token: &[String]) -> bool {
    match roles_requeridos(metodo, ruta) {
        Some(permitidos) => roles_del_token.iter().any(|r| permitidos.contains(&r.as_str())),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(r: &[&str]) -> Vec<String> {
        r.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn lector_puede_leer_pero_no_crear() {
        assert!(autorizado("GET", "/artistas", &roles(&[LECTOR])));
        assert!(!autorizado("POST", "/artistas", &roles(&[LECTOR])));
    }

    #[test]
    fn organizador_puede_todo() {
        assert!(autorizado("GET", "/artistas", &roles(&[LECTOR, ORGANIZADOR])));
        assert!(autorizado("POST", "/artistas", &roles(&[ORGANIZADOR])));
    }

    #[test]
    fn sin_roles_o_ruta_desconocida_se_niega() {
        assert!(!autorizado("GET", "/artistas", &roles(&[])));
        assert!(!autorizado("DELETE", "/artistas", &roles(&[ORGANIZADOR])));
        assert!(!autorizado("GET", "/eventos", &roles(&[ORGANIZADOR])));
    }
}
