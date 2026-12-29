//! The languages of the interface. English texts double as the keys, so a text
//! without a translation is simply shown in English.
//!
//! Text meant for AI assistants (the export and `flyleaf mcp`) is not
//! translated, and neither is anything people wrote themselves.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    English,
    German,
    Spanish,
    Italian,
}

impl Language {
    pub const ALL: [Language; 4] =
        [Language::English, Language::German, Language::Spanish, Language::Italian];

    /// Its name in the language itself, so that everybody can find their own.
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::German => "Deutsch",
            Language::Spanish => "Español",
            Language::Italian => "Italiano",
        }
    }

    /// The first language in the computer's list of preferences that the app
    /// speaks, or English.
    pub fn of_computer() -> Language {
        static FOUND: LazyLock<Language> = LazyLock::new(|| {
            sys_locale::get_locales().find_map(|tag| Language::from_tag(&tag)).unwrap_or(Language::English)
        });
        *FOUND
    }

    /// From a tag such as "de-AT" or "es_ES.UTF-8".
    fn from_tag(tag: &str) -> Option<Language> {
        match tag.split(['-', '_', '.', '@']).next()?.to_ascii_lowercase().as_str() {
            "en" => Some(Language::English),
            "de" => Some(Language::German),
            "es" => Some(Language::Spanish),
            "it" => Some(Language::Italian),
            _ => None,
        }
    }
}

/// The language in use. English until the app sets it.
static CURRENT: AtomicU8 = AtomicU8::new(Language::English as u8);

pub fn set(language: Language) {
    CURRENT.store(language as u8, Ordering::Relaxed);
}

/// A text in the language in use.
pub fn t(english: &str) -> &str {
    static LOOKUP: LazyLock<HashMap<&str, &[&str; 4]>> =
        LazyLock::new(|| TEXTS.iter().map(|row| (row[0], row)).collect());
    match CURRENT.load(Ordering::Relaxed) as usize {
        0 => english,
        column => LOOKUP.get(english).map_or(english, |row| row[column]),
    }
}

/// A text with values put in place of its `{names}`.
pub fn tf(english: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut rest = t(english);
    let mut out = String::with_capacity(rest.len() + 16);
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((name, after)) = after.split_once('}') else {
            out.push('{');
            rest = after;
            continue;
        };
        if let Some((_, value)) = values.iter().find(|(n, _)| *n == name) {
            out.push_str(&value.to_string());
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// English, German, Spanish, Italian: the order of [`Language`].
#[rustfmt::skip]
static TEXTS: &[[&str; 4]] = &[
    // Buttons
    ["OK", "OK", "Aceptar", "OK"],
    ["Cancel", "Abbrechen", "Cancelar", "Annulla"],
    ["Save", "Speichern", "Guardar", "Salva"],
    ["Apply", "Anwenden", "Aplicar", "Applica"],
    ["Close", "Schließen", "Cerrar", "Chiudi"],
    ["Delete", "Löschen", "Eliminar", "Elimina"],
    ["Delete…", "Löschen…", "Eliminar…", "Elimina…"],
    ["Restore", "Wiederherstellen", "Restaurar", "Ripristina"],
    ["Remove", "Entfernen", "Quitar", "Rimuovi"],
    ["Open", "Öffnen", "Abrir", "Apri"],
    ["Rename…", "Umbenennen…", "Cambiar nombre…", "Rinomina…"],
    ["Hide", "Ausblenden", "Ocultar", "Nascondi"],
    ["Dismiss", "Ausblenden", "Descartar", "Ignora"],
    ["Choose…", "Auswählen…", "Elegir…", "Scegli…"],
    ["Don't save", "Nicht speichern", "No guardar", "Non salvare"],
    ["Keep editing", "Weiter bearbeiten", "Seguir editando", "Continua a modificare"],
    ["Undo", "Rückgängig", "Deshacer", "Annulla"],
    ["Redo", "Wiederholen", "Rehacer", "Ripeti"],
    ["Settings", "Einstellungen", "Ajustes", "Impostazioni"],
    // Library
    ["your books", "deine Bücher", "tus libros", "i tuoi libri"],
    ["Your books", "Deine Bücher", "Tus libros", "I tuoi libri"],
    ["Books", "Bücher", "Libros", "Libri"],
    ["Back to your books", "Zurück zu deinen Büchern", "Volver a tus libros", "Torna ai tuoi libri"],
    ["New book", "Neues Buch", "Nuevo libro", "Nuovo libro"],
    ["Untitled book", "Unbenanntes Buch", "Libro sin título", "Libro senza titolo"],
    ["New folder", "Neuer Ordner", "Nueva carpeta", "Nuova cartella"],
    ["Title", "Titel", "Título", "Titolo"],
    ["Name", "Name", "Nombre", "Nome"],
    ["Join a shared book", "Geteiltem Buch beitreten", "Unirse a un libro compartido", "Entra in un libro condiviso"],
    ["Enter an invite code somebody sent you", "Gib einen Einladungscode ein, den du bekommen hast", "Introduce un código de invitación que te hayan enviado", "Inserisci un codice di invito che hai ricevuto"],
    ["This folder is empty. Drag books onto it, or create one here.", "Dieser Ordner ist leer. Ziehe Bücher darauf oder erstelle hier eins.", "Esta carpeta está vacía. Arrastra libros a ella o crea uno aquí.", "Questa cartella è vuota. Trascinaci dei libri o creane uno qui."],
    ["No books yet. Create one with \"New book\".", "Noch keine Bücher. Erstelle eins mit „Neues Buch“.", "Aún no hay libros. Crea uno con «Nuevo libro».", "Ancora nessun libro. Creane uno con «Nuovo libro»."],
    ["Rename book", "Buch umbenennen", "Cambiar nombre del libro", "Rinomina libro"],
    ["Delete book", "Buch löschen", "Eliminar libro", "Elimina libro"],
    ["Delete \"{title}\" from this computer? This cannot be undone.", "„{title}“ von diesem Computer löschen? Das kann nicht rückgängig gemacht werden.", "¿Eliminar «{title}» de este ordenador? No se puede deshacer.", "Eliminare «{title}» da questo computer? L'operazione non può essere annullata."],
    ["Rename folder", "Ordner umbenennen", "Cambiar nombre de la carpeta", "Rinomina cartella"],
    ["Delete folder", "Ordner löschen", "Eliminar carpeta", "Elimina cartella"],
    ["Delete the folder \"{name}\"? The books and folders in it are kept and move out of it.", "Den Ordner „{name}“ löschen? Die Bücher und Ordner darin bleiben erhalten und werden herausgenommen.", "¿Eliminar la carpeta «{name}»? Los libros y carpetas que contiene se conservan y salen de ella.", "Eliminare la cartella «{name}»? I libri e le cartelle che contiene vengono conservati e spostati fuori."],
    ["Move to", "Verschieben nach", "Mover a", "Sposta in"],
    ["1 book", "1 Buch", "1 libro", "1 libro"],
    ["{count} books", "{count} Bücher", "{count} libros", "{count} libri"],
    [", 1 folder", ", 1 Ordner", ", 1 carpeta", ", 1 cartella"],
    [", {inner} folders", ", {inner} Ordner", ", {inner} carpetas", ", {inner} cartelle"],
    ["1 page", "1 Seite", "1 página", "1 pagina"],
    ["{n} pages", "{n} Seiten", "{n} páginas", "{n} pagine"],
    ["Choose icon…", "Symbol auswählen…", "Elegir icono…", "Scegli icona…"],
    ["Remove icon", "Symbol entfernen", "Quitar icono", "Rimuovi icona"],
    ["Could not open the book", "Das Buch konnte nicht geöffnet werden", "No se pudo abrir el libro", "Impossibile aprire il libro"],
    ["Could not create the book", "Das Buch konnte nicht erstellt werden", "No se pudo crear el libro", "Impossibile creare il libro"],
    ["Could not rename the book", "Das Buch konnte nicht umbenannt werden", "No se pudo cambiar el nombre del libro", "Impossibile rinominare il libro"],
    ["Could not change the icon", "Das Symbol konnte nicht geändert werden", "No se pudo cambiar el icono", "Impossibile cambiare l'icona"],
    ["That picture could not be used", "Dieses Bild kann nicht verwendet werden", "No se pudo usar esa imagen", "Impossibile usare questa immagine"],
    ["That picture could not be used: {e}", "Dieses Bild kann nicht verwendet werden: {e}", "No se pudo usar esa imagen: {e}", "Impossibile usare questa immagine: {e}"],
    ["not a Flyleaf book", "kein Flyleaf-Buch", "no es un libro de Flyleaf", "non è un libro di Flyleaf"],
    ["just now", "gerade eben", "ahora mismo", "proprio ora"],
    ["{n} min ago", "vor {n} Min.", "hace {n} min", "{n} min fa"],
    ["{n} h ago", "vor {n} Std.", "hace {n} h", "{n} h fa"],
    ["1 day ago", "vor 1 Tag", "hace 1 día", "1 giorno fa"],
    ["{n} days ago", "vor {n} Tagen", "hace {n} días", "{n} giorni fa"],
    // Sharing
    ["Share", "Teilen", "Compartir", "Condividi"],
    ["Sharing…", "Geteilt…", "Compartiendo…", "In condivisione…"],
    ["Sharing", "Geteilt", "Compartiendo", "In condivisione"],
    ["Connected", "Verbunden", "Conectado", "Connesso"],
    ["Disconnected", "Getrennt", "Desconectado", "Disconnesso"],
    ["Not shared", "Nicht geteilt", "Sin compartir", "Non condiviso"],
    ["Starting…", "Wird gestartet…", "Iniciando…", "Avvio…"],
    ["Connecting…", "Verbinden…", "Conectando…", "Connessione…"],
    ["Opening connection…", "Verbindung wird geöffnet…", "Abriendo conexión…", "Apertura della connessione…"],
    ["{status} - 1 person", "{status} - 1 Person", "{status} - 1 persona", "{status} - 1 persona"],
    ["{status} - {n} people", "{status} - {n} Personen", "{status} - {n} personas", "{status} - {n} persone"],
    ["Invite others to work on this book with you", "Lade andere ein, mit dir an diesem Buch zu arbeiten", "Invita a otras personas a trabajar contigo en este libro", "Invita altre persone a lavorare con te su questo libro"],
    ["Share this book", "Dieses Buch teilen", "Compartir este libro", "Condividi questo libro"],
    ["Sharing lets other people open and edit this book with you, live. Your computer hosts the session and the others connect straight to it, so the book is only reachable while you keep it open.", "Beim Teilen können andere dieses Buch live mit dir öffnen und bearbeiten. Die Sitzung läuft auf deinem Computer und die anderen verbinden sich direkt damit. Das Buch ist also nur erreichbar, solange du es geöffnet hast.", "Al compartir, otras personas pueden abrir y editar este libro contigo en directo. La sesión se aloja en tu ordenador y los demás se conectan directamente a él, así que el libro solo está disponible mientras lo tengas abierto.", "Con la condivisione altre persone possono aprire e modificare questo libro insieme a te, in tempo reale. La sessione è ospitata dal tuo computer e gli altri vi si collegano direttamente, quindi il libro è raggiungibile solo finché lo tieni aperto."],
    ["Password (optional)", "Passwort (optional)", "Contraseña (opcional)", "Password (facoltativa)"],
    ["Start sharing", "Teilen starten", "Empezar a compartir", "Avvia condivisione"],
    ["Stop sharing", "Teilen beenden", "Dejar de compartir", "Interrompi condivisione"],
    ["Leave session", "Sitzung verlassen", "Salir de la sesión", "Lascia la sessione"],
    ["Send this invite code to the people you want to work with:", "Sende diesen Einladungscode an alle, mit denen du arbeiten möchtest:", "Envía este código de invitación a las personas con las que quieras trabajar:", "Invia questo codice di invito alle persone con cui vuoi lavorare:"],
    ["Nobody has joined yet.", "Noch ist niemand beigetreten.", "Aún no se ha unido nadie.", "Non è ancora entrato nessuno."],
    ["1 person has joined.", "1 Person ist beigetreten.", "Se ha unido 1 persona.", "È entrata 1 persona."],
    ["{n} people have joined.", "{n} Personen sind beigetreten.", "Se han unido {n} personas.", "Sono entrate {n} persone."],
    ["Copy invite code", "Einladungscode kopieren", "Copiar código de invitación", "Copia codice di invito"],
    ["You are connected to a book somebody else is sharing. Your copy stays on this computer after you leave.", "Du bist mit einem Buch verbunden, das jemand anderes teilt. Deine Kopie bleibt auf diesem Computer, auch wenn du die Sitzung verlässt.", "Estás conectado a un libro que comparte otra persona. Tu copia se queda en este ordenador cuando salgas.", "Sei connesso a un libro condiviso da un'altra persona. La tua copia resta su questo computer anche dopo che sei uscito."],
    ["Paste the invite code you were sent:", "Füge den Einladungscode ein, den du bekommen hast:", "Pega el código de invitación que te enviaron:", "Incolla il codice di invito che hai ricevuto:"],
    ["Password (leave empty if there is none)", "Passwort (leer lassen, wenn es keines gibt)", "Contraseña (déjala vacía si no hay)", "Password (lascia vuoto se non c'è)"],
    ["Join", "Beitreten", "Unirse", "Entra"],
    ["Joining…", "Beitreten…", "Uniéndose…", "Accesso…"],
    ["Could not join", "Beitritt fehlgeschlagen", "No se pudo entrar", "Impossibile entrare"],
    ["That invite code is not valid.", "Dieser Einladungscode ist ungültig.", "Ese código de invitación no es válido.", "Questo codice di invito non è valido."],
    ["Wrong password.", "Falsches Passwort.", "Contraseña incorrecta.", "Password errata."],
    ["Could not reach the host. Are they still sharing?", "Der Host ist nicht erreichbar. Wird das Buch noch geteilt?", "No se pudo contactar con el anfitrión. ¿Sigue compartiendo?", "Impossibile raggiungere l'host. Sta ancora condividendo?"],
    ["This session needs a password.", "Für diese Sitzung wird ein Passwort benötigt.", "Esta sesión necesita una contraseña.", "Questa sessione richiede una password."],
    ["The connection to the host was lost.", "Die Verbindung zum Host wurde unterbrochen.", "Se perdió la conexión con el anfitrión.", "La connessione con l'host è stata persa."],
    ["The host ended the session.", "Der Host hat die Sitzung beendet.", "El anfitrión terminó la sesión.", "L'host ha terminato la sessione."],
    ["Session ended", "Sitzung beendet", "Sesión terminada", "Sessione terminata"],
    ["Session ended: {reason}", "Sitzung beendet: {reason}", "Sesión terminada: {reason}", "Sessione terminata: {reason}"],
    ["Session closed", "Sitzung geschlossen", "Sesión cerrada", "Sessione chiusa"],
    ["Your copy of the book is saved in your books.", "Deine Kopie des Buchs ist bei deinen Büchern gespeichert.", "Tu copia del libro está guardada en tus libros.", "La tua copia del libro è salvata tra i tuoi libri."],
    ["{name} joined", "{name} ist beigetreten", "{name} se ha unido", "{name} partecipa alla sessione"],
    ["You started sharing this book", "Du teilst jetzt dieses Buch", "Has empezado a compartir este libro", "Hai iniziato a condividere questo libro"],
    ["Guest", "Gast", "Invitado", "Ospite"],
    ["You", "Du", "Tú", "Tu"],
    // Export and versions
    ["Export", "Exportieren", "Exportar", "Esporta"],
    ["Export as text, for example to give to an AI", "Als Text exportieren, zum Beispiel für eine KI", "Exportar como texto, por ejemplo para dárselo a una IA", "Esporta come testo, per esempio da dare a un'IA"],
    ["Export as text", "Als Text exportieren", "Exportar como texto", "Esporta come testo"],
    ["A Markdown description of the content, with its comments, that you can paste into an AI assistant or keep as notes.", "Eine Beschreibung des Inhalts in Markdown, samt Kommentaren, die du in einen KI-Assistenten einfügen oder als Notizen aufbewahren kannst. Sie ist auf Englisch.", "Una descripción del contenido en Markdown, con sus comentarios, que puedes pegar en un asistente de IA o guardar como notas. Está en inglés.", "Una descrizione del contenuto in Markdown, con i commenti, che puoi incollare in un assistente IA o conservare come appunti. È in inglese."],
    ["This page", "Diese Seite", "Esta página", "Questa pagina"],
    ["This section", "Dieser Abschnitt", "Esta sección", "Questa sezione"],
    ["Whole book", "Ganzes Buch", "Todo el libro", "Tutto il libro"],
    ["{n} characters. Freehand drawing and pictures are only summarized.", "{n} Zeichen. Freihandzeichnungen und Bilder werden nur zusammengefasst.", "{n} caracteres. Los dibujos a mano y las imágenes solo se resumen.", "{n} caratteri. I disegni a mano libera e le immagini sono solo riassunti."],
    ["Copy to clipboard", "Kopieren", "Copiar", "Copia"],
    ["Save to file…", "Als Datei speichern…", "Guardar en archivo…", "Salva su file…"],
    ["Save picture…", "Bild speichern…", "Guardar imagen…", "Salva immagine…"],
    ["The export was copied to the clipboard.", "Der Export wurde in die Zwischenablage kopiert.", "La exportación se copió al portapapeles.", "L'esportazione è stata copiata negli appunti."],
    ["Exported to {path}", "Exportiert nach {path}", "Exportado a {path}", "Esportato in {path}"],
    ["Could not write the export: {e}", "Der Export konnte nicht gespeichert werden: {e}", "No se pudo guardar la exportación: {e}", "Impossibile salvare l'esportazione: {e}"],
    ["Open a page to save its picture.", "Öffne eine Seite, um ihr Bild zu speichern.", "Abre una página para guardar su imagen.", "Apri una pagina per salvarne l'immagine."],
    ["Picture", "Bild", "Imagen", "Immagine"],
    ["Pictures", "Bilder", "Imágenes", "Immagini"],
    ["Picture saved to {path}", "Bild gespeichert unter {path}", "Imagen guardada en {path}", "Immagine salvata in {path}"],
    ["Could not save the picture: {e}", "Das Bild konnte nicht gespeichert werden: {e}", "No se pudo guardar la imagen: {e}", "Impossibile salvare l'immagine: {e}"],
    ["Versions", "Versionen", "Versiones", "Versioni"],
    ["Save and restore versions of this book", "Versionen dieses Buchs speichern und wiederherstellen", "Guardar y restaurar versiones de este libro", "Salva e ripristina versioni di questo libro"],
    ["A version remembers the whole book as it is now, so you can come back to it later.", "Eine Version merkt sich das ganze Buch, wie es jetzt ist, damit du später dahin zurückkehren kannst.", "Una versión guarda todo el libro tal como está ahora, para que puedas volver a él más tarde.", "Una versione ricorda tutto il libro com'è adesso, così puoi tornarci più tardi."],
    ["Name for the current state", "Name für den aktuellen Stand", "Nombre para el estado actual", "Nome per lo stato attuale"],
    ["Save version", "Version speichern", "Guardar versión", "Salva versione"],
    ["No versions saved yet.", "Noch keine Versionen gespeichert.", "Aún no hay versiones guardadas.", "Ancora nessuna versione salvata."],
    ["Open as copy", "Als Kopie öffnen", "Abrir como copia", "Apri come copia"],
    ["Save this version as a separate book", "Diese Version als eigenes Buch speichern", "Guardar esta versión como un libro aparte", "Salva questa versione come libro separato"],
    ["Version {n}", "Version {n}", "Versión {n}", "Versione {n}"],
    ["Restore version", "Version wiederherstellen", "Restaurar versión", "Ripristina versione"],
    ["Bring the whole book back to \"{label}\"? Changes made since then are lost unless you saved them as a version. Everyone in the session gets the restored book.", "Das ganze Buch auf „{label}“ zurücksetzen? Spätere Änderungen gehen verloren, wenn du sie nicht als Version gespeichert hast. Alle in der Sitzung bekommen das wiederhergestellte Buch.", "¿Devolver todo el libro a «{label}»? Los cambios posteriores se pierden si no los has guardado como versión. Todos en la sesión reciben el libro restaurado.", "Riportare tutto il libro a «{label}»? Le modifiche successive vanno perse se non le hai salvate come versione. Tutti nella sessione ricevono il libro ripristinato."],
    ["Copy saved", "Kopie gespeichert", "Copia guardada", "Copia salvata"],
    ["That version is now a separate book in your library.", "Diese Version ist jetzt ein eigenes Buch in deiner Bibliothek.", "Esa versión es ahora un libro aparte en tu biblioteca.", "Quella versione è ora un libro separato nella tua libreria."],
    ["Could not copy that version", "Diese Version konnte nicht kopiert werden", "No se pudo copiar esa versión", "Impossibile copiare quella versione"],
    ["Could not restore that version", "Diese Version konnte nicht wiederhergestellt werden", "No se pudo restaurar esa versión", "Impossibile ripristinare quella versione"],
    ["version not found", "Version nicht gefunden", "versión no encontrada", "versione non trovata"],
    ["the page is too large to draw", "die Seite ist zu groß zum Zeichnen", "la página es demasiado grande para dibujarla", "la pagina è troppo grande per essere disegnata"],
    // Editor
    ["Could not save: {e}", "Speichern fehlgeschlagen: {e}", "No se pudo guardar: {e}", "Impossibile salvare: {e}"],
    ["Could not merge a change: {e}", "Eine Änderung konnte nicht übernommen werden: {e}", "No se pudo incorporar un cambio: {e}", "Impossibile integrare una modifica: {e}"],
    ["Saving…", "Wird gespeichert…", "Guardando…", "Salvataggio…"],
    ["All changes saved", "Alle Änderungen gespeichert", "Todos los cambios guardados", "Tutte le modifiche salvate"],
    ["This book has no pages yet. Add one from the outline.", "Dieses Buch hat noch keine Seiten. Füge links im Inhalt eine hinzu.", "Este libro aún no tiene páginas. Añade una desde el índice.", "Questo libro non ha ancora pagine. Aggiungine una dall'indice."],
    ["Choose an icon for this book", "Symbol für dieses Buch auswählen", "Elegir un icono para este libro", "Scegli un'icona per questo libro"],
    ["Click to rename this book", "Klicken, um dieses Buch umzubenennen", "Haz clic para cambiar el nombre de este libro", "Fai clic per rinominare questo libro"],
    ["Contents", "Inhalt", "Índice", "Indice"],
    ["+ Section", "+ Abschnitt", "+ Sección", "+ Sezione"],
    ["+ Add page", "+ Seite hinzufügen", "+ Añadir página", "+ Aggiungi pagina"],
    ["Add page", "Seite hinzufügen", "Añadir página", "Aggiungi pagina"],
    ["Add subsection", "Unterabschnitt hinzufügen", "Añadir subsección", "Aggiungi sottosezione"],
    ["Section", "Abschnitt", "Sección", "Sezione"],
    ["Subsection", "Unterabschnitt", "Subsección", "Sottosezione"],
    ["Section 1", "Abschnitt 1", "Sección 1", "Sezione 1"],
    ["Page 1", "Seite 1", "Página 1", "Pagina 1"],
    ["Page {n}", "Seite {n}", "Página {n}", "Pagina {n}"],
    ["New section", "Neuer Abschnitt", "Nueva sección", "Nuova sezione"],
    ["New subsection", "Neuer Unterabschnitt", "Nueva subsección", "Nuova sottosezione"],
    ["New page", "Neue Seite", "Nueva página", "Nuova pagina"],
    ["That section no longer exists.", "Diesen Abschnitt gibt es nicht mehr.", "Esa sección ya no existe.", "Quella sezione non esiste più."],
    ["Rename section", "Abschnitt umbenennen", "Cambiar nombre de la sección", "Rinomina sezione"],
    ["Rename page", "Seite umbenennen", "Cambiar nombre de la página", "Rinomina pagina"],
    ["Move up", "Nach oben", "Subir", "Sposta su"],
    ["Move down", "Nach unten", "Bajar", "Sposta giù"],
    ["Move into", "Verschieben in", "Mover dentro de", "Sposta dentro"],
    ["Move to section", "In Abschnitt verschieben", "Mover a la sección", "Sposta nella sezione"],
    ["Top level", "Oberste Ebene", "Nivel superior", "Livello principale"],
    ["Delete section…", "Abschnitt löschen…", "Eliminar sección…", "Elimina sezione…"],
    ["Delete section", "Abschnitt löschen", "Eliminar sección", "Elimina sezione"],
    ["Delete \"{title}\" and its pages ({pages})?", "„{title}“ samt Seiten ({pages}) löschen?", "¿Eliminar «{title}» y sus páginas ({pages})?", "Eliminare «{title}» e le sue pagine ({pages})?"],
    ["Delete \"{title}\", its subsections ({n}) and all their pages ({pages})?", "„{title}“ samt Unterabschnitten ({n}) und allen Seiten ({pages}) löschen?", "¿Eliminar «{title}», sus subsecciones ({n}) y todas sus páginas ({pages})?", "Eliminare «{title}», le sue sottosezioni ({n}) e tutte le loro pagine ({pages})?"],
    ["Delete page…", "Seite löschen…", "Eliminar página…", "Elimina pagina…"],
    ["Delete page", "Seite löschen", "Eliminar página", "Elimina pagina"],
    ["Delete the page \"{title}\"?", "Die Seite „{title}“ löschen?", "¿Eliminar la página «{title}»?", "Eliminare la pagina «{title}»?"],
    ["Chat", "Chat", "Chat", "Chat"],
    ["Talk with the people in this session", "Sprich mit den Leuten in dieser Sitzung", "Habla con las personas de esta sesión", "Parla con le persone in questa sessione"],
    ["Write a message", "Nachricht schreiben", "Escribe un mensaje", "Scrivi un messaggio"],
    ["Not shared yet", "Noch nicht geteilt", "Aún sin compartir", "Non ancora condiviso"],
    ["No messages yet.", "Noch keine Nachrichten.", "Aún no hay mensajes.", "Ancora nessun messaggio."],
    ["Share this book to chat with the people you invite.", "Teile dieses Buch, um mit den Eingeladenen zu chatten.", "Comparte este libro para chatear con las personas que invites.", "Condividi questo libro per chattare con le persone che inviti."],
    ["Comments", "Kommentare", "Comentarios", "Commenti"],
    ["Comments kept with this page", "Kommentare zu dieser Seite", "Comentarios de esta página", "Commenti di questa pagina"],
    ["Open a page to see its comments.", "Öffne eine Seite, um ihre Kommentare zu sehen.", "Abre una página para ver sus comentarios.", "Apri una pagina per vederne i commenti."],
    ["Write a comment", "Kommentar schreiben", "Escribe un comentario", "Scrivi un commento"],
    ["No comments yet.", "Noch keine Kommentare.", "Aún no hay comentarios.", "Ancora nessun commento."],
    ["resolved", "erledigt", "resueltos", "risolti"],
    ["Resolve", "Erledigen", "Resolver", "Risolvi"],
    ["Reopen", "Wieder öffnen", "Reabrir", "Riapri"],
    ["Insert a picture", "Bild einfügen", "Insertar una imagen", "Inserisci un'immagine"],
    ["Could not insert that picture: {e}", "Dieses Bild konnte nicht eingefügt werden: {e}", "No se pudo insertar esa imagen: {e}", "Impossibile inserire questa immagine: {e}"],
    ["Line colour", "Linienfarbe", "Color de línea", "Colore della linea"],
    ["No fill", "Keine Füllung", "Sin relleno", "Nessun riempimento"],
    ["Fill colour", "Füllfarbe", "Color de relleno", "Colore di riempimento"],
    ["Line thickness", "Linienstärke", "Grosor de línea", "Spessore della linea"],
    ["Zoom in", "Vergrößern", "Acercar", "Ingrandisci"],
    ["Zoom out", "Verkleinern", "Alejar", "Riduci"],
    ["Reset the view", "Ansicht zurücksetzen", "Restablecer la vista", "Reimposta la vista"],
    // Widgets
    ["Widgets", "Bausteine", "Componentes", "Componenti"],
    ["Show or hide the palette of interface widgets", "Palette mit Oberflächen-Bausteinen ein- oder ausblenden", "Mostrar u ocultar la paleta de componentes de interfaz", "Mostra o nascondi la tavolozza dei componenti d'interfaccia"],
    ["On", "An", "Activado", "Attivo"],
    ["Selected", "Ausgewählt", "Seleccionado", "Selezionato"],
    ["Checked", "Angehakt", "Marcado", "Spuntato"],
    ["Selected tab", "Ausgewählter Tab", "Pestaña seleccionada", "Scheda selezionata"],
    ["Disabled", "Deaktiviert", "Desactivado", "Disattivato"],
    ["Double-click it to edit the tab names, separated by commas.", "Doppelklicke darauf, um die Tab-Namen zu bearbeiten, getrennt durch Kommas.", "Haz doble clic para editar los nombres de las pestañas, separados por comas.", "Fai doppio clic per modificare i nomi delle schede, separati da virgole."],
    ["Double-click its title to rename it.", "Doppelklicke auf den Titel, um ihn zu ändern.", "Haz doble clic en el título para cambiarlo.", "Fai doppio clic sul titolo per cambiarlo."],
    ["Double-click it on the page to edit its label.", "Doppelklicke auf der Seite darauf, um die Beschriftung zu ändern.", "Haz doble clic en la página para editar su texto.", "Fai doppio clic sulla pagina per modificarne l'etichetta."],
    ["Drag it onto the page, or click it and then click on the page.", "Ziehe es auf die Seite, oder klicke es an und dann auf die Seite.", "Arrástralo a la página, o haz clic en él y luego en la página.", "Trascinalo sulla pagina, oppure fai clic su di esso e poi sulla pagina."],
    ["Widgets dropped in a window, panel or tabs stay inside it. Hold Alt while dragging to pull one out.", "Bausteine in einem Fenster, Bereich oder Tabs bleiben darin. Halte beim Ziehen Alt gedrückt, um einen herauszuholen.", "Los componentes que sueltes en una ventana, panel o pestañas se quedan dentro. Mantén Alt al arrastrar para sacar uno.", "I componenti rilasciati in una finestra, un pannello o delle schede restano all'interno. Tieni premuto Alt mentre trascini per tirarne fuori uno."],
    ["Select and move", "Auswählen und verschieben", "Seleccionar y mover", "Seleziona e sposta"],
    ["Pan the page (or hold Space)", "Seite verschieben (oder Leertaste halten)", "Desplazar la página (o mantén Espacio)", "Scorri la pagina (o tieni premuto Spazio)"],
    ["Pen", "Stift", "Lápiz", "Penna"],
    ["Eraser", "Radierer", "Borrador", "Gomma"],
    ["Rectangle", "Rechteck", "Rectángulo", "Rettangolo"],
    ["Ellipse", "Ellipse", "Elipse", "Ellisse"],
    ["Diamond", "Raute", "Rombo", "Rombo"],
    ["Line", "Linie", "Línea", "Linea"],
    ["Arrow", "Pfeil", "Flecha", "Freccia"],
    ["Text", "Text", "Texto", "Testo"],
    ["Sticky note", "Haftnotiz", "Nota adhesiva", "Nota adesiva"],
    ["Window", "Fenster", "Ventana", "Finestra"],
    ["Button", "Schaltfläche", "Botón", "Pulsante"],
    ["Text field", "Textfeld", "Campo de texto", "Campo di testo"],
    ["Checkbox", "Kontrollkästchen", "Casilla", "Casella di spunta"],
    ["Radio button", "Optionsfeld", "Botón de opción", "Pulsante di opzione"],
    ["Toggle", "Schalter", "Interruptor", "Interruttore"],
    ["Dropdown", "Auswahlliste", "Lista desplegable", "Menu a tendina"],
    ["Slider", "Schieberegler", "Deslizador", "Cursore"],
    ["Progress bar", "Fortschrittsbalken", "Barra de progreso", "Barra di avanzamento"],
    ["Tabs", "Tabs", "Pestañas", "Schede"],
    ["Panel", "Bereich", "Panel", "Pannello"],
    ["Freehand stroke", "Freihandstrich", "Trazo a mano", "Tratto a mano libera"],
    ["Option", "Option", "Opción", "Opzione"],
    ["Setting", "Einstellung", "Ajuste", "Impostazione"],
    ["Tab 1, Tab 2, Tab 3", "Tab 1, Tab 2, Tab 3", "Pestaña 1, Pestaña 2, Pestaña 3", "Scheda 1, Scheda 2, Scheda 3"],
    ["Edit text", "Text bearbeiten", "Editar texto", "Modifica testo"],
    ["Bring to front", "In den Vordergrund", "Traer al frente", "Porta in primo piano"],
    ["Send to back", "In den Hintergrund", "Enviar al fondo", "Porta in secondo piano"],
    ["Duplicate", "Duplizieren", "Duplicar", "Duplica"],
    ["Del", "Entf", "Supr", "Canc"],
    // First start
    ["Welcome to Flyleaf", "Willkommen bei Flyleaf", "Te damos la bienvenida a Flyleaf", "Ti diamo il benvenuto in Flyleaf"],
    ["Choose your language", "Wähle deine Sprache", "Elige tu idioma", "Scegli la lingua"],
    ["Who are you?", "Wer bist du?", "¿Quién eres?", "Chi sei?"],
    ["Choose how Flyleaf looks", "Wähle das Aussehen von Flyleaf", "Elige el aspecto de Flyleaf", "Scegli l'aspetto di Flyleaf"],
    ["You can change all of this later in the settings.", "Du kannst das alles später in den Einstellungen ändern.", "Puedes cambiar todo esto más tarde en los ajustes.", "Puoi cambiare tutto questo più tardi nelle impostazioni."],
    ["Next", "Weiter", "Siguiente", "Avanti"],
    ["Back", "Zurück", "Atrás", "Indietro"],
    ["Skip", "Überspringen", "Omitir", "Salta"],
    ["Start", "Loslegen", "Empezar", "Inizia"],
    // Settings
    ["Profile", "Profil", "Perfil", "Profilo"],
    ["Appearance", "Darstellung", "Apariencia", "Aspetto"],
    ["Page", "Seite", "Página", "Pagina"],
    ["Keybinds", "Tastenkürzel", "Atajos de teclado", "Scorciatoie"],
    ["Sharing and chat", "Teilen und Chat", "Compartir y chat", "Condivisione e chat"],
    ["AI assistant", "KI-Assistent", "Asistente de IA", "Assistente IA"],
    ["Files", "Dateien", "Archivos", "File"],
    ["About", "Über", "Acerca de", "Informazioni"],
    ["Changes applied.", "Änderungen angewendet.", "Cambios aplicados.", "Modifiche applicate."],
    ["You have unsaved changes.", "Du hast ungespeicherte Änderungen.", "Tienes cambios sin guardar.", "Hai modifiche non salvate."],
    ["Unsaved changes", "Ungespeicherte Änderungen", "Cambios sin guardar", "Modifiche non salvate"],
    ["Save the changes you made to your settings?", "Deine Änderungen an den Einstellungen speichern?", "¿Guardar los cambios que has hecho en los ajustes?", "Salvare le modifiche fatte alle impostazioni?"],
    ["Shown to the people you share books with.", "Sichtbar für alle, mit denen du Bücher teilst.", "Lo ven las personas con las que compartes libros.", "Visibile alle persone con cui condividi i libri."],
    ["Colour", "Farbe", "Color", "Colore"],
    ["Shown on your cursor and chat messages", "Sichtbar an deinem Mauszeiger und deinen Nachrichten", "Se muestra en tu cursor y tus mensajes", "Mostrato sul tuo cursore e nei tuoi messaggi"],
    ["Your picture", "Dein Bild", "Tu imagen", "La tua immagine"],
    ["Language", "Sprache", "Idioma", "Lingua"],
    ["Automatic · {name}", "Automatisch · {name}", "Automático · {name}", "Automatico · {name}"],
    ["Automatic uses the language of this computer.", "„Automatisch“ verwendet die Sprache dieses Computers.", "«Automático» usa el idioma de este ordenador.", "«Automatico» usa la lingua di questo computer."],
    ["Style", "Stil", "Estilo", "Stile"],
    ["Classic", "Klassisch", "Clásico", "Classico"],
    ["Light or dark", "Hell oder dunkel", "Claro u oscuro", "Chiaro o scuro"],
    ["Same as system", "Wie das System", "Igual que el sistema", "Come il sistema"],
    ["Light", "Hell", "Claro", "Chiaro"],
    ["Dark", "Dunkel", "Oscuro", "Scuro"],
    ["Size of the app", "Größe der App", "Tamaño de la aplicación", "Dimensione dell'app"],
    ["Makes text, buttons and panels larger or smaller. Ctrl + and Ctrl - change it too, at any time.", "Macht Text, Schaltflächen und Leisten größer oder kleiner. Geht auch jederzeit mit Strg + und Strg -.", "Agranda o reduce el texto, los botones y los paneles. También puedes cambiarlo en cualquier momento con Ctrl + y Ctrl -.", "Ingrandisce o riduce testo, pulsanti e pannelli. Puoi cambiarla in qualsiasi momento anche con Ctrl + e Ctrl -."],
    ["Panels", "Leisten", "Paneles", "Pannelli"],
    ["Show the minimap", "Übersichtskarte anzeigen", "Mostrar el minimapa", "Mostra la minimappa"],
    ["Show the widget palette", "Baustein-Palette anzeigen", "Mostrar la paleta de componentes", "Mostra la tavolozza dei componenti"],
    ["Background", "Hintergrund", "Fondo", "Sfondo"],
    ["Show a grid", "Raster anzeigen", "Mostrar una cuadrícula", "Mostra una griglia"],
    ["Writing", "Schreiben", "Escritura", "Scrittura"],
    ["Double-click an empty spot to start typing", "Doppelklick auf eine leere Stelle, um zu schreiben", "Doble clic en un espacio vacío para escribir", "Doppio clic su uno spazio vuoto per scrivere"],
    ["Size of new text", "Größe von neuem Text", "Tamaño del texto nuevo", "Dimensione del nuovo testo"],
    ["Mouse wheel", "Mausrad", "Rueda del ratón", "Rotellina del mouse"],
    ["Moves the page (hold Ctrl to zoom)", "Verschiebt die Seite (Strg halten zum Zoomen)", "Desplaza la página (mantén Ctrl para hacer zoom)", "Scorre la pagina (tieni premuto Ctrl per lo zoom)"],
    ["Zooms in and out", "Zoomt hinein und heraus", "Acerca y aleja", "Ingrandisce e riduce"],
    ["Keyboard", "Tastatur", "Teclado", "Tastiera"],
    ["Press a key for \"{name}\", or Esc to cancel.", "Drücke eine Taste für „{name}“ oder Esc zum Abbrechen.", "Pulsa una tecla para «{name}» o Esc para cancelar.", "Premi un tasto per «{name}» o Esc per annullare."],
    ["Remove shortcut", "Kürzel entfernen", "Quitar atajo", "Rimuovi scorciatoia"],
    ["no key", "keine Taste", "sin tecla", "nessun tasto"],
    ["Drag a tool onto a key, or click it and press the key you want.", "Ziehe ein Werkzeug auf eine Taste, oder klicke es an und drücke die gewünschte Taste.", "Arrastra una herramienta a una tecla, o haz clic en ella y pulsa la tecla que quieras.", "Trascina uno strumento su un tasto, oppure fai clic su di esso e premi il tasto che vuoi."],
    ["Restore default keybinds", "Standard-Tastenkürzel wiederherstellen", "Restaurar atajos predeterminados", "Ripristina scorciatoie predefinite"],
    ["Dropping a tool on a key that is in use swaps the two. Delete, Backspace, Esc, Space and the Ctrl shortcuts always stay the same.", "Liegt schon ein Werkzeug auf der Taste, tauschen die beiden. Entf, Rücktaste, Esc, Leertaste und die Strg-Kürzel bleiben immer gleich.", "Si sueltas una herramienta en una tecla ocupada, se intercambian. Supr, Retroceso, Esc, Espacio y los atajos con Ctrl no cambian nunca.", "Se rilasci uno strumento su un tasto già usato, i due si scambiano. Canc, Backspace, Esc, Spazio e le scorciatoie con Ctrl restano sempre uguali."],
    ["Pan", "Seite verschieben", "Desplazar", "Scorri"],
    ["Select", "Auswählen", "Seleccionar", "Seleziona"],
    ["Delete selection", "Auswahl löschen", "Eliminar selección", "Elimina selezione"],
    ["Moving and selecting", "Bewegen und auswählen", "Mover y seleccionar", "Spostare e selezionare"],
    ["Drawing", "Zeichnen", "Dibujo", "Disegno"],
    ["Shapes and lines", "Formen und Linien", "Formas y líneas", "Forme e linee"],
    ["Interface widgets", "Oberflächen-Bausteine", "Componentes de interfaz", "Componenti d'interfaccia"],
    ["English (QWERTY)", "Englisch (QWERTY)", "Inglés (QWERTY)", "Inglese (QWERTY)"],
    ["German (QWERTZ)", "Deutsch (QWERTZ)", "Alemán (QWERTZ)", "Tedesco (QWERTZ)"],
    ["French (AZERTY)", "Französisch (AZERTY)", "Francés (AZERTY)", "Francese (AZERTY)"],
    ["Spanish (QWERTY)", "Spanisch (QWERTY)", "Español (QWERTY)", "Spagnolo (QWERTY)"],
    ["While working together", "Bei der Zusammenarbeit", "Al trabajar juntos", "Mentre si lavora insieme"],
    ["Show other people's cursors", "Mauszeiger der anderen anzeigen", "Mostrar los cursores de los demás", "Mostra i cursori degli altri"],
    ["Show what others are drawing before they finish", "Zeigen, was andere gerade zeichnen", "Mostrar lo que dibujan los demás antes de que terminen", "Mostra cosa disegnano gli altri prima che finiscano"],
    ["Chat sound", "Chat-Ton", "Sonido del chat", "Suono della chat"],
    ["Play a sound when a message arrives in the background", "Ton abspielen, wenn im Hintergrund eine Nachricht ankommt", "Reproducir un sonido al recibir un mensaje en segundo plano", "Riproduci un suono quando arriva un messaggio in background"],
    ["Volume", "Lautstärke", "Volumen", "Volume"],
    ["Listen", "Anhören", "Escuchar", "Ascolta"],
    ["Let Claude see my books", "Claude meine Bücher sehen lassen", "Permitir que Claude vea mis libros", "Permetti a Claude di vedere i miei libri"],
    ["Claude Desktop was not found on this computer.", "Claude Desktop wurde auf diesem Computer nicht gefunden.", "No se encontró Claude Desktop en este ordenador.", "Claude Desktop non è stato trovato su questo computer."],
    ["Flyleaf has moved since you connected Claude, so it needs connecting again.", "Flyleaf liegt seit dem Verbinden mit Claude an einem anderen Ort und muss neu verbunden werden.", "Flyleaf ha cambiado de sitio desde que conectaste Claude, así que hay que conectarlo de nuevo.", "Flyleaf è stato spostato da quando hai collegato Claude, quindi va ricollegato."],
    ["Connect again", "Neu verbinden", "Conectar de nuevo", "Ricollega"],
    ["Claude can look at the pages of all your books and leave comments. It cannot change your pages. Pages it looks at are sent to Claude. Untick this to remove the connection completely.", "Claude kann die Seiten aller deiner Bücher ansehen und Kommentare hinterlassen, aber deine Seiten nicht ändern. Angesehene Seiten werden an Claude gesendet. Entferne das Häkchen, um die Verbindung vollständig zu entfernen.", "Claude puede ver las páginas de todos tus libros y dejar comentarios, pero no puede cambiar tus páginas. Las páginas que mira se envían a Claude. Desmarca esta opción para quitar la conexión por completo.", "Claude può guardare le pagine di tutti i tuoi libri e lasciare commenti, ma non può modificare le tue pagine. Le pagine che guarda vengono inviate a Claude. Togli la spunta per rimuovere del tutto il collegamento."],
    ["Claude is connected. Restart Claude, then ask it about your Flyleaf books.", "Claude ist verbunden. Starte Claude neu und frag dann nach deinen Flyleaf-Büchern.", "Claude está conectado. Reinicia Claude y pregúntale por tus libros de Flyleaf.", "Claude è collegato. Riavvia Claude, poi chiedigli dei tuoi libri di Flyleaf."],
    ["Claude is disconnected. Restart Claude to finish.", "Claude ist getrennt. Starte Claude neu, um das abzuschließen.", "Claude está desconectado. Reinicia Claude para terminar.", "Claude è scollegato. Riavvia Claude per completare."],
    ["Your other settings were saved, but Claude's connection could not be changed: {e}", "Deine anderen Einstellungen wurden gespeichert, aber die Verbindung zu Claude konnte nicht geändert werden: {e}", "Tus otros ajustes se guardaron, pero no se pudo cambiar la conexión con Claude: {e}", "Le altre impostazioni sono state salvate, ma non è stato possibile modificare il collegamento con Claude: {e}"],
    ["could not find where Flyleaf is installed", "der Installationsort von Flyleaf wurde nicht gefunden", "no se encontró dónde está instalado Flyleaf", "impossibile trovare dove è installato Flyleaf"],
    ["no settings folder on this computer", "kein Einstellungsordner auf diesem Computer", "no hay carpeta de ajustes en este ordenador", "nessuna cartella delle impostazioni su questo computer"],
    ["could not read Claude's settings file", "die Einstellungsdatei von Claude konnte nicht gelesen werden", "no se pudo leer el archivo de ajustes de Claude", "impossibile leggere il file delle impostazioni di Claude"],
    ["could not write Claude's settings file", "die Einstellungsdatei von Claude konnte nicht geschrieben werden", "no se pudo escribir el archivo de ajustes de Claude", "impossibile scrivere il file delle impostazioni di Claude"],
    ["Claude's settings file is not in the expected format, so it was left untouched", "die Einstellungsdatei von Claude hat nicht das erwartete Format und wurde nicht verändert", "el archivo de ajustes de Claude no tiene el formato esperado, así que no se ha tocado", "il file delle impostazioni di Claude non è nel formato previsto, quindi non è stato modificato"],
    ["Copy setup command", "Einrichtungsbefehl kopieren", "Copiar comando de configuración", "Copia comando di configurazione"],
    ["Copied. Paste it into a terminal and press Enter.", "Kopiert. Füge ihn in ein Terminal ein und drücke die Eingabetaste.", "Copiado. Pégalo en un terminal y pulsa Intro.", "Copiato. Incollalo in un terminale e premi Invio."],
    ["For people who use Claude in a terminal.", "Für alle, die Claude im Terminal verwenden.", "Para quienes usan Claude en un terminal.", "Per chi usa Claude in un terminale."],
    ["Open folder", "Ordner öffnen", "Abrir carpeta", "Apri cartella"],
    ["Books are saved on this computer automatically. Copy this folder to back them up.", "Bücher werden automatisch auf diesem Computer gespeichert. Kopiere diesen Ordner, um sie zu sichern.", "Los libros se guardan automáticamente en este ordenador. Copia esta carpeta para hacer una copia de seguridad.", "I libri vengono salvati automaticamente su questo computer. Copia questa cartella per farne un backup."],
    ["Start over", "Zurücksetzen", "Empezar de cero", "Ricominciare"],
    ["Restore default settings", "Standardeinstellungen wiederherstellen", "Restaurar ajustes predeterminados", "Ripristina impostazioni predefinite"],
    ["Your name, colour, picture, language and books are kept. Takes effect when you save.", "Name, Farbe, Bild, Sprache und Bücher bleiben erhalten. Wirksam, sobald du speicherst.", "Se conservan tu nombre, color, imagen, idioma y libros. Se aplica al guardar.", "Nome, colore, immagine, lingua e libri vengono conservati. Ha effetto quando salvi."],
    ["Books of pages you can write, draw and sketch on, alone or together.", "Bücher voller Seiten zum Schreiben, Zeichnen und Skizzieren, allein oder zusammen.", "Libros con páginas para escribir, dibujar y hacer bocetos, a solas o en compañía.", "Libri di pagine su cui scrivere, disegnare e fare schizzi, da soli o insieme."],
    ["Sharing goes straight from one computer to the other, encrypted, with no server of ours in between.", "Geteilt wird direkt von Computer zu Computer, verschlüsselt und ohne einen Server von uns dazwischen.", "Se comparte directamente de un ordenador a otro, con cifrado y sin ningún servidor nuestro de por medio.", "La condivisione avviene direttamente da un computer all'altro, crittografata, senza nessun nostro server in mezzo."],
    ["Built with", "Erstellt mit", "Hecho con", "Realizzato con"],
    ["for the interface", "für die Oberfläche", "para la interfaz", "per l'interfaccia"],
    ["for editing together and version history", "für gemeinsames Bearbeiten und den Versionsverlauf", "para editar juntos y el historial de versiones", "per la modifica condivisa e la cronologia delle versioni"],
    ["for direct connections between computers", "für direkte Verbindungen zwischen Computern", "para las conexiones directas entre ordenadores", "per le connessioni dirette tra computer"],
    ["for the icons", "für die Symbole", "para los iconos", "per le icone"],
    ["for text on pages", "für Text auf Seiten", "para el texto de las páginas", "per il testo delle pagine"],
    ["Patrick Hand license", "Lizenz von Patrick Hand", "Licencia de Patrick Hand", "Licenza di Patrick Hand"],
    ["Licence", "Lizenz", "Licencia", "Licenza"],
    ["You may read the code and share unmodified copies. Modified versions may not be distributed.", "Du darfst den Code lesen und unveränderte Kopien weitergeben. Veränderte Versionen dürfen nicht verbreitet werden.", "Puedes leer el código y compartir copias sin modificar. No se permite distribuir versiones modificadas.", "Puoi leggere il codice e condividere copie non modificate. Le versioni modificate non possono essere distribuite."],
    ["Read the full licence", "Vollständige Lizenz lesen", "Leer la licencia completa", "Leggi la licenza completa"],
    ["Copy version details", "Versionsdetails kopieren", "Copiar datos de la versión", "Copia dettagli della versione"],
];
