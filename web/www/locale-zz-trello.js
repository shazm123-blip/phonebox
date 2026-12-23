'use strict';
// PhoneBox interface translations for the Task board widget (Trello), its settings and its rule (docs/TRELLO.md). See
// docs/DEVELOPMENT.md for the locale checks.
// Loads after locale-zz-night.js and uses its deep merge (check-release.py parses the literal below).
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "en": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Connect Trello (for the Task board widget and the \"a Trello card is due\" rule)",
      "s.trello.hint": "Read-only: the agent reads the open cards assigned to you every 5 minutes, only while a Task board widget or an enabled rule uses them, and never changes anything in Trello. Paste the API key of a Power-Up of your own and a read-only token. They are write-only: this page never shows them again, and they go only to api.trello.com, never to the phone or the log. Step by step: docs/TRELLO.md.",
      "s.trello.key": "API key",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Remove the saved key",
      "s.trello.removeToken": "Remove the saved token",
      "w.trello.title": "Task board",
      "w.trello.turnOn": "Turn on Trello in Settings › General",
      "w.trello.none": "No cards to show",
      "w.trello.overdue": "{n} overdue",
      "w.trello.opening": "Opening on the PC…",
      "w.trello.openFailed": "Could not open the card"
    }
  },
  "tr": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Trello'yu bağla (Görev panosu widget'ı ve \"bir Trello kartının süresi doluyor\" kuralı için)",
      "s.trello.hint": "Salt okunur: ajan size atanmış açık kartları 5 dakikada bir, yalnızca bir Görev panosu widget'ı veya etkin bir kural onları kullanırken okur ve Trello'da hiçbir şeyi değiştirmez. Kendi Power-Up'ınızın API anahtarını ve salt okunur bir token yapıştırın. Bunlar yalnızca yazılabilir: bu sayfa onları bir daha göstermez, yalnızca api.trello.com'a gider, telefona veya günlüğe asla gitmez. Adım adım: docs/TRELLO.md.",
      "s.trello.key": "API anahtarı",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Kayıtlı anahtarı kaldır",
      "s.trello.removeToken": "Kayıtlı token'ı kaldır",
      "w.trello.title": "Görev panosu",
      "w.trello.turnOn": "Ayarlar › Genel'den Trello'yu açın",
      "w.trello.none": "Gösterilecek kart yok",
      "w.trello.overdue": "{n} gecikmiş",
      "w.trello.opening": "Bilgisayarda açılıyor…",
      "w.trello.openFailed": "Kart açılamadı"
    },
    "catalog": {
      "Task board": "Görev panosu",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Son tarihe göre Trello kartlarınız: gecikmiş, bugün ve sıradakiler; panosu, listesi ve etiketleriyle (salt okunur; bir Trello API anahtarı ve token gerekir, bkz. docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Gösterilecek panolar, ada göre, virgülle ayrılmış (boş = tümü)",
      "Show cards marked done": "Tamamlandı olarak işaretli kartları göster",
      "Show cards without a due date": "Son tarihi olmayan kartları göster",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Kartları bilgisayarda aç (bir dokunuş kartı bilgisayarın tarayıcısında açar)",
      "a Trello card is due (today or overdue)": "bir Trello kartının süresi doluyor (bugün veya gecikmiş)",
      "any board (or: work|home)": "herhangi bir pano (veya: is|ev)"
    }
  },
  "de": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Trello verbinden (für das Widget Aufgabenboard und die Regel „eine Trello-Karte ist fällig“)",
      "s.trello.hint": "Nur lesend: Der Agent liest alle 5 Minuten die offenen Karten, die dir zugewiesen sind, nur solange ein Aufgabenboard-Widget oder eine aktive Regel sie nutzt, und ändert nie etwas in Trello. Füge den API-Schlüssel eines eigenen Power-Ups und ein Token mit reinem Lesezugriff ein. Beide sind nur schreibbar: Diese Seite zeigt sie nie wieder an, und sie gehen nur an api.trello.com, nie ans Telefon oder ins Protokoll. Schritt für Schritt: docs/TRELLO.md.",
      "s.trello.key": "API-Schlüssel",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Gespeicherten Schlüssel entfernen",
      "s.trello.removeToken": "Gespeichertes Token entfernen",
      "w.trello.title": "Aufgabenboard",
      "w.trello.turnOn": "Schalte Trello unter Einstellungen › Allgemein ein",
      "w.trello.none": "Keine Karten anzuzeigen",
      "w.trello.overdue": "{n} überfällig",
      "w.trello.opening": "Wird am PC geöffnet…",
      "w.trello.openFailed": "Die Karte konnte nicht geöffnet werden"
    },
    "catalog": {
      "Task board": "Aufgabenboard",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Deine Trello-Karten nach Fälligkeit: überfällig, heute und demnächst, mit Board, Liste und Labels (nur lesend; braucht einen Trello-API-Schlüssel und ein Token, siehe docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Anzuzeigende Boards, nach Name, durch Kommas getrennt (leer = alle)",
      "Show cards marked done": "Als erledigt markierte Karten anzeigen",
      "Show cards without a due date": "Karten ohne Fälligkeitsdatum anzeigen",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Karten am PC öffnen (ein Tippen öffnet die Karte im Browser des Computers)",
      "a Trello card is due (today or overdue)": "eine Trello-Karte ist fällig (heute oder überfällig)",
      "any board (or: work|home)": "jedes Board (oder: arbeit|zuhause)"
    }
  },
  "fr": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Connecter Trello (pour le widget Tableau de tâches et la règle « une carte Trello arrive à échéance »)",
      "s.trello.hint": "Lecture seule : l'agent lit les cartes ouvertes qui vous sont assignées toutes les 5 minutes, seulement tant qu'un widget Tableau de tâches ou une règle active les utilise, et ne modifie jamais rien dans Trello. Collez la clé d'API d'un Power-Up à vous et un jeton en lecture seule. Ils sont en écriture seule : cette page ne les affiche plus jamais, et ils ne vont qu'à api.trello.com, jamais au téléphone ni dans le journal. Pas à pas : docs/TRELLO.md.",
      "s.trello.key": "Clé d'API",
      "s.trello.token": "Jeton",
      "s.trello.removeKey": "Supprimer la clé enregistrée",
      "s.trello.removeToken": "Supprimer le jeton enregistré",
      "w.trello.title": "Tableau de tâches",
      "w.trello.turnOn": "Activez Trello dans Réglages › Général",
      "w.trello.none": "Aucune carte à afficher",
      "w.trello.overdue": "{n} en retard",
      "w.trello.opening": "Ouverture sur le PC…",
      "w.trello.openFailed": "Impossible d'ouvrir la carte"
    },
    "catalog": {
      "Task board": "Tableau de tâches",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Vos cartes Trello par échéance : en retard, aujourd'hui et à venir, avec leur tableau, leur liste et leurs étiquettes (lecture seule ; nécessite une clé d'API et un jeton Trello, voir docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Tableaux à afficher, par nom, séparés par des virgules (vide = tous)",
      "Show cards marked done": "Afficher les cartes marquées comme terminées",
      "Show cards without a due date": "Afficher les cartes sans échéance",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Ouvrir les cartes sur le PC (un appui ouvre la carte dans le navigateur de l'ordinateur)",
      "a Trello card is due (today or overdue)": "une carte Trello arrive à échéance (aujourd'hui ou en retard)",
      "any board (or: work|home)": "n'importe quel tableau (ou : travail|maison)"
    }
  },
  "es": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Conectar Trello (para el widget Tablero de tareas y la regla \"vence una tarjeta de Trello\")",
      "s.trello.hint": "Solo lectura: el agente lee las tarjetas abiertas asignadas a ti cada 5 minutos, solo mientras un widget Tablero de tareas o una regla activa las usa, y nunca cambia nada en Trello. Pega la clave de API de un Power-Up propio y un token de solo lectura. Son de solo escritura: esta página no vuelve a mostrarlos, y solo van a api.trello.com, nunca al teléfono ni al registro. Paso a paso: docs/TRELLO.md.",
      "s.trello.key": "Clave de API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Quitar la clave guardada",
      "s.trello.removeToken": "Quitar el token guardado",
      "w.trello.title": "Tablero de tareas",
      "w.trello.turnOn": "Activa Trello en Ajustes › General",
      "w.trello.none": "No hay tarjetas para mostrar",
      "w.trello.overdue": "{n} vencidas",
      "w.trello.opening": "Abriendo en el PC…",
      "w.trello.openFailed": "No se pudo abrir la tarjeta"
    },
    "catalog": {
      "Task board": "Tablero de tareas",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Tus tarjetas de Trello por fecha de vencimiento: vencidas, de hoy y próximas, con su tablero, lista y etiquetas (solo lectura; necesita una clave de API y un token de Trello, ver docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Tableros a mostrar, por nombre, separados por comas (vacío = todos)",
      "Show cards marked done": "Mostrar las tarjetas marcadas como hechas",
      "Show cards without a due date": "Mostrar las tarjetas sin fecha de vencimiento",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Abrir las tarjetas en el PC (un toque abre la tarjeta en el navegador del ordenador)",
      "a Trello card is due (today or overdue)": "vence una tarjeta de Trello (hoy o ya vencida)",
      "any board (or: work|home)": "cualquier tablero (o: trabajo|casa)"
    }
  },
  "it": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Collega Trello (per il widget Bacheca attività e la regola \"una scheda Trello è in scadenza\")",
      "s.trello.hint": "Sola lettura: l'agente legge le schede aperte assegnate a te ogni 5 minuti, solo mentre un widget Bacheca attività o una regola attiva le usa, e non cambia mai nulla in Trello. Incolla la chiave API di un tuo Power-Up e un token di sola lettura. Sono di sola scrittura: questa pagina non li mostra più, e vanno solo ad api.trello.com, mai al telefono né nel registro. Passo per passo: docs/TRELLO.md.",
      "s.trello.key": "Chiave API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Rimuovi la chiave salvata",
      "s.trello.removeToken": "Rimuovi il token salvato",
      "w.trello.title": "Bacheca attività",
      "w.trello.turnOn": "Attiva Trello in Impostazioni › Generali",
      "w.trello.none": "Nessuna scheda da mostrare",
      "w.trello.overdue": "{n} scadute",
      "w.trello.opening": "Apertura sul PC…",
      "w.trello.openFailed": "Impossibile aprire la scheda"
    },
    "catalog": {
      "Task board": "Bacheca attività",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Le tue schede Trello per scadenza: scadute, di oggi e prossime, con bacheca, lista ed etichette (sola lettura; servono una chiave API e un token di Trello, vedi docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Bacheche da mostrare, per nome, separate da virgole (vuoto = tutte)",
      "Show cards marked done": "Mostra le schede segnate come completate",
      "Show cards without a due date": "Mostra le schede senza scadenza",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Apri le schede sul PC (un tocco apre la scheda nel browser del computer)",
      "a Trello card is due (today or overdue)": "una scheda Trello è in scadenza (oggi o scaduta)",
      "any board (or: work|home)": "qualsiasi bacheca (o: lavoro|casa)"
    }
  },
  "pt": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Ligar o Trello (para o widget Quadro de tarefas e a regra \"um cartão do Trello vence\")",
      "s.trello.hint": "Só leitura: o agente lê os cartões abertos atribuídos a si a cada 5 minutos, só enquanto um widget Quadro de tarefas ou uma regra ativa os usa, e nunca altera nada no Trello. Cole a chave de API de um Power-Up seu e um token só de leitura. São só de escrita: esta página nunca os volta a mostrar, e vão só para api.trello.com, nunca para o telefone nem para o registo. Passo a passo: docs/TRELLO.md.",
      "s.trello.key": "Chave de API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Remover a chave guardada",
      "s.trello.removeToken": "Remover o token guardado",
      "w.trello.title": "Quadro de tarefas",
      "w.trello.turnOn": "Ative o Trello em Definições › Geral",
      "w.trello.none": "Sem cartões para mostrar",
      "w.trello.overdue": "{n} em atraso",
      "w.trello.opening": "A abrir no PC…",
      "w.trello.openFailed": "Não foi possível abrir o cartão"
    },
    "catalog": {
      "Task board": "Quadro de tarefas",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Os seus cartões do Trello por data limite: em atraso, de hoje e próximos, com o quadro, a lista e as etiquetas (só leitura; precisa de uma chave de API e de um token do Trello, ver docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Quadros a mostrar, por nome, separados por vírgulas (vazio = todos)",
      "Show cards marked done": "Mostrar os cartões marcados como concluídos",
      "Show cards without a due date": "Mostrar os cartões sem data limite",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Abrir os cartões no PC (um toque abre o cartão no navegador do computador)",
      "a Trello card is due (today or overdue)": "um cartão do Trello vence (hoje ou em atraso)",
      "any board (or: work|home)": "qualquer quadro (ou: trabalho|casa)"
    }
  },
  "pt-BR": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Conectar o Trello (para o widget Quadro de tarefas e a regra \"um cartão do Trello vence\")",
      "s.trello.hint": "Somente leitura: o agente lê os cartões abertos atribuídos a você a cada 5 minutos, só enquanto um widget Quadro de tarefas ou uma regra ativa os usa, e nunca muda nada no Trello. Cole a chave de API de um Power-Up seu e um token somente leitura. Eles são somente gravação: esta página nunca os mostra de novo, e eles vão só para api.trello.com, nunca para o celular nem para o log. Passo a passo: docs/TRELLO.md.",
      "s.trello.key": "Chave de API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Remover a chave salva",
      "s.trello.removeToken": "Remover o token salvo",
      "w.trello.title": "Quadro de tarefas",
      "w.trello.turnOn": "Ative o Trello em Configurações › Geral",
      "w.trello.none": "Nenhum cartão para mostrar",
      "w.trello.overdue": "{n} atrasados",
      "w.trello.opening": "Abrindo no PC…",
      "w.trello.openFailed": "Não foi possível abrir o cartão"
    },
    "catalog": {
      "Task board": "Quadro de tarefas",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Seus cartões do Trello por data de entrega: atrasados, de hoje e próximos, com quadro, lista e etiquetas (somente leitura; precisa de uma chave de API e de um token do Trello, veja docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Quadros a mostrar, por nome, separados por vírgulas (vazio = todos)",
      "Show cards marked done": "Mostrar os cartões marcados como concluídos",
      "Show cards without a due date": "Mostrar os cartões sem data de entrega",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Abrir os cartões no PC (um toque abre o cartão no navegador do computador)",
      "a Trello card is due (today or overdue)": "um cartão do Trello vence (hoje ou atrasado)",
      "any board (or: work|home)": "qualquer quadro (ou: trabalho|casa)"
    }
  },
  "ro": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Conectează Trello (pentru widgetul Panou de sarcini și regula „un card Trello are termenul azi”)",
      "s.trello.hint": "Doar citire: agentul citește la fiecare 5 minute cardurile deschise atribuite ție, doar cât timp un widget Panou de sarcini sau o regulă activă le folosește, și nu schimbă niciodată nimic în Trello. Lipește cheia API a unui Power-Up propriu și un token doar pentru citire. Sunt doar pentru scriere: această pagină nu le mai afișează, iar ele merg doar la api.trello.com, niciodată la telefon sau în jurnal. Pas cu pas: docs/TRELLO.md.",
      "s.trello.key": "Cheie API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Șterge cheia salvată",
      "s.trello.removeToken": "Șterge tokenul salvat",
      "w.trello.title": "Panou de sarcini",
      "w.trello.turnOn": "Activează Trello în Setări › General",
      "w.trello.none": "Niciun card de afișat",
      "w.trello.overdue": "{n} întârziate",
      "w.trello.opening": "Se deschide pe PC…",
      "w.trello.openFailed": "Cardul nu a putut fi deschis"
    },
    "catalog": {
      "Task board": "Panou de sarcini",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Cardurile tale Trello după termen: întârziate, de azi și următoarele, cu panoul, lista și etichetele lor (doar citire; necesită o cheie API și un token Trello, vezi docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Panouri de afișat, după nume, separate prin virgule (gol = toate)",
      "Show cards marked done": "Afișează cardurile marcate ca finalizate",
      "Show cards without a due date": "Afișează cardurile fără termen",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Deschide cardurile pe PC (o atingere deschide cardul în browserul computerului)",
      "a Trello card is due (today or overdue)": "un card Trello are termenul (azi sau depășit)",
      "any board (or: work|home)": "orice panou (sau: munca|acasa)"
    }
  },
  "nl": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Trello koppelen (voor de widget Takenbord en de regel \"een Trello-kaart vervalt\")",
      "s.trello.hint": "Alleen lezen: de agent leest elke 5 minuten de open kaarten die aan jou zijn toegewezen, alleen zolang een Takenbord-widget of een actieve regel ze gebruikt, en verandert nooit iets in Trello. Plak de API-sleutel van een eigen Power-Up en een token met alleen leesrechten. Ze zijn alleen-schrijven: deze pagina toont ze nooit meer, en ze gaan alleen naar api.trello.com, nooit naar de telefoon of het logboek. Stap voor stap: docs/TRELLO.md.",
      "s.trello.key": "API-sleutel",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Opgeslagen sleutel verwijderen",
      "s.trello.removeToken": "Opgeslagen token verwijderen",
      "w.trello.title": "Takenbord",
      "w.trello.turnOn": "Zet Trello aan in Instellingen › Algemeen",
      "w.trello.none": "Geen kaarten om te tonen",
      "w.trello.overdue": "{n} te laat",
      "w.trello.opening": "Wordt geopend op de pc…",
      "w.trello.openFailed": "Kon de kaart niet openen"
    },
    "catalog": {
      "Task board": "Takenbord",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Je Trello-kaarten op vervaldatum: te laat, vandaag en binnenkort, met hun bord, lijst en labels (alleen lezen; vraagt een Trello-API-sleutel en -token, zie docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Te tonen borden, op naam, gescheiden door komma's (leeg = alle)",
      "Show cards marked done": "Kaarten tonen die als klaar zijn gemarkeerd",
      "Show cards without a due date": "Kaarten zonder vervaldatum tonen",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Kaarten openen op de pc (een tik opent de kaart in de browser van de computer)",
      "a Trello card is due (today or overdue)": "een Trello-kaart vervalt (vandaag of te laat)",
      "any board (or: work|home)": "elk bord (of: werk|thuis)"
    }
  },
  "pl": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Połącz z Trello (dla widżetu Tablica zadań i reguły „termin karty Trello”)",
      "s.trello.hint": "Tylko odczyt: agent co 5 minut odczytuje otwarte karty przypisane do ciebie, tylko gdy używa ich widżet Tablica zadań lub włączona reguła, i nigdy niczego nie zmienia w Trello. Wklej klucz API własnego Power-Upa i token tylko do odczytu. Są tylko do zapisu: ta strona nigdy ich ponownie nie pokaże, a trafiają wyłącznie do api.trello.com, nigdy do telefonu ani do dziennika. Krok po kroku: docs/TRELLO.md.",
      "s.trello.key": "Klucz API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Usuń zapisany klucz",
      "s.trello.removeToken": "Usuń zapisany token",
      "w.trello.title": "Tablica zadań",
      "w.trello.turnOn": "Włącz Trello w Ustawienia › Ogólne",
      "w.trello.none": "Brak kart do pokazania",
      "w.trello.overdue": "Po terminie: {n}",
      "w.trello.opening": "Otwieranie na komputerze…",
      "w.trello.openFailed": "Nie udało się otworzyć karty"
    },
    "catalog": {
      "Task board": "Tablica zadań",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Twoje karty z Trello według terminu: po terminie, na dziś i najbliższe, z tablicą, listą i etykietami (tylko odczyt; wymaga klucza API i tokenu Trello, zob. docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Tablice do pokazania, po nazwie, oddzielone przecinkami (puste = wszystkie)",
      "Show cards marked done": "Pokazuj karty oznaczone jako ukończone",
      "Show cards without a due date": "Pokazuj karty bez terminu",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Otwieraj karty na komputerze (dotknięcie otwiera kartę w przeglądarce komputera)",
      "a Trello card is due (today or overdue)": "termin karty Trello (dziś lub po terminie)",
      "any board (or: work|home)": "dowolna tablica (lub: praca|dom)"
    }
  },
  "ru": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Подключить Trello (для виджета «Доска задач» и правила «срок карточки Trello»)",
      "s.trello.hint": "Только чтение: агент каждые 5 минут читает открытые карточки, назначенные вам, только пока их использует виджет «Доска задач» или включённое правило, и ничего не меняет в Trello. Вставьте API-ключ своего Power-Up и токен только для чтения. Они только для записи: эта страница больше их не покажет, и они уходят только на api.trello.com, никогда на телефон или в журнал. Пошагово: docs/TRELLO.md.",
      "s.trello.key": "API-ключ",
      "s.trello.token": "Токен",
      "s.trello.removeKey": "Удалить сохранённый ключ",
      "s.trello.removeToken": "Удалить сохранённый токен",
      "w.trello.title": "Доска задач",
      "w.trello.turnOn": "Включите Trello в Настройки › Общие",
      "w.trello.none": "Нет карточек",
      "w.trello.overdue": "Просрочено: {n}",
      "w.trello.opening": "Открывается на ПК…",
      "w.trello.openFailed": "Не удалось открыть карточку"
    },
    "catalog": {
      "Task board": "Доска задач",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Ваши карточки Trello по сроку: просроченные, на сегодня и ближайшие, с доской, списком и метками (только чтение; нужны API-ключ и токен Trello, см. docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Какие доски показывать, по названию, через запятую (пусто = все)",
      "Show cards marked done": "Показывать карточки, отмеченные как выполненные",
      "Show cards without a due date": "Показывать карточки без срока",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Открывать карточки на ПК (касание открывает карточку в браузере компьютера)",
      "a Trello card is due (today or overdue)": "срок карточки Trello (сегодня или просрочена)",
      "any board (or: work|home)": "любая доска (или: работа|дом)"
    }
  },
  "el": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Σύνδεση Trello (για το widget Πίνακας εργασιών και τον κανόνα «λήγει μια κάρτα Trello»)",
      "s.trello.hint": "Μόνο ανάγνωση: ο πράκτορας διαβάζει κάθε 5 λεπτά τις ανοιχτές κάρτες που σας έχουν ανατεθεί, μόνο όσο τις χρησιμοποιεί ένα widget Πίνακας εργασιών ή ένας ενεργός κανόνας, και δεν αλλάζει ποτέ τίποτα στο Trello. Επικολλήστε το κλειδί API ενός δικού σας Power-Up και ένα token μόνο ανάγνωσης. Είναι μόνο εγγραφής: αυτή η σελίδα δεν τα ξαναδείχνει, και πηγαίνουν μόνο στο api.trello.com, ποτέ στο τηλέφωνο ή στο αρχείο καταγραφής. Βήμα βήμα: docs/TRELLO.md.",
      "s.trello.key": "Κλειδί API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Αφαίρεση του αποθηκευμένου κλειδιού",
      "s.trello.removeToken": "Αφαίρεση του αποθηκευμένου token",
      "w.trello.title": "Πίνακας εργασιών",
      "w.trello.turnOn": "Ενεργοποιήστε το Trello στις Ρυθμίσεις › Γενικά",
      "w.trello.none": "Δεν υπάρχουν κάρτες",
      "w.trello.overdue": "{n} εκπρόθεσμες",
      "w.trello.opening": "Άνοιγμα στον υπολογιστή…",
      "w.trello.openFailed": "Δεν ήταν δυνατό το άνοιγμα της κάρτας"
    },
    "catalog": {
      "Task board": "Πίνακας εργασιών",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Οι κάρτες σας στο Trello κατά προθεσμία: εκπρόθεσμες, σήμερα και επόμενες, με πίνακα, λίστα και ετικέτες (μόνο ανάγνωση· χρειάζεται κλειδί API και token του Trello, δείτε docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Πίνακες προς εμφάνιση, κατά όνομα, χωρισμένοι με κόμμα (κενό = όλοι)",
      "Show cards marked done": "Εμφάνιση καρτών που έχουν σημειωθεί ως ολοκληρωμένες",
      "Show cards without a due date": "Εμφάνιση καρτών χωρίς προθεσμία",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Άνοιγμα καρτών στον υπολογιστή (ένα πάτημα ανοίγει την κάρτα στον περιηγητή του υπολογιστή)",
      "a Trello card is due (today or overdue)": "λήγει μια κάρτα Trello (σήμερα ή εκπρόθεσμη)",
      "any board (or: work|home)": "οποιοσδήποτε πίνακας (ή: δουλειά|σπίτι)"
    }
  },
  "vi": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Kết nối Trello (cho tiện ích Bảng công việc và quy tắc \"thẻ Trello đến hạn\")",
      "s.trello.hint": "Chỉ đọc: tác nhân đọc các thẻ đang mở được giao cho bạn mỗi 5 phút, chỉ khi tiện ích Bảng công việc hoặc một quy tắc đang bật dùng đến, và không bao giờ thay đổi gì trong Trello. Dán khóa API của một Power-Up của riêng bạn và một mã thông báo chỉ đọc. Chúng chỉ ghi: trang này không bao giờ hiển thị lại, và chúng chỉ gửi tới api.trello.com, không bao giờ tới điện thoại hay nhật ký. Từng bước: docs/TRELLO.md.",
      "s.trello.key": "Khóa API",
      "s.trello.token": "Mã thông báo",
      "s.trello.removeKey": "Xóa khóa đã lưu",
      "s.trello.removeToken": "Xóa mã thông báo đã lưu",
      "w.trello.title": "Bảng công việc",
      "w.trello.turnOn": "Bật Trello trong Cài đặt › Chung",
      "w.trello.none": "Không có thẻ nào để hiển thị",
      "w.trello.overdue": "{n} quá hạn",
      "w.trello.opening": "Đang mở trên máy tính…",
      "w.trello.openFailed": "Không mở được thẻ"
    },
    "catalog": {
      "Task board": "Bảng công việc",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Các thẻ Trello của bạn theo hạn: quá hạn, hôm nay và sắp tới, kèm bảng, danh sách và nhãn (chỉ đọc; cần khóa API và mã thông báo Trello, xem docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Các bảng cần hiển thị, theo tên, cách nhau bằng dấu phẩy (để trống = tất cả)",
      "Show cards marked done": "Hiển thị thẻ đã đánh dấu hoàn thành",
      "Show cards without a due date": "Hiển thị thẻ không có hạn",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Mở thẻ trên máy tính (chạm để mở thẻ trong trình duyệt của máy tính)",
      "a Trello card is due (today or overdue)": "thẻ Trello đến hạn (hôm nay hoặc quá hạn)",
      "any board (or: work|home)": "bảng bất kỳ (hoặc: congviec|nha)"
    }
  },
  "zh": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "连接 Trello（用于任务看板小组件和“Trello 卡片到期”规则）",
      "s.trello.hint": "只读：代理每 5 分钟读取一次分配给你的未归档卡片，仅在任务看板小组件或已启用的规则使用它们时读取，且从不更改 Trello 中的任何内容。粘贴你自己的 Power-Up 的 API 密钥和一个只读令牌。它们只能写入：此页面不会再显示它们，它们只发送到 api.trello.com，绝不会发送到手机或写入日志。分步说明：docs/TRELLO.md。",
      "s.trello.key": "API 密钥",
      "s.trello.token": "令牌",
      "s.trello.removeKey": "移除已保存的密钥",
      "s.trello.removeToken": "移除已保存的令牌",
      "w.trello.title": "任务看板",
      "w.trello.turnOn": "请在 设置 › 通用 中开启 Trello",
      "w.trello.none": "没有可显示的卡片",
      "w.trello.overdue": "{n} 张逾期",
      "w.trello.opening": "正在电脑上打开…",
      "w.trello.openFailed": "无法打开卡片"
    },
    "catalog": {
      "Task board": "任务看板",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "按截止日期列出你的 Trello 卡片：逾期、今天和即将到期，附带所在看板、列表和标签（只读；需要 Trello API 密钥和令牌，见 docs/TRELLO.md）。",
      "Boards to show, by name, separated by commas (empty = all)": "要显示的看板，按名称，用逗号分隔（留空 = 全部）",
      "Show cards marked done": "显示已标记为完成的卡片",
      "Show cards without a due date": "显示没有截止日期的卡片",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "在电脑上打开卡片（轻触即在电脑的浏览器中打开卡片）",
      "a Trello card is due (today or overdue)": "Trello 卡片到期（今天或已逾期）",
      "any board (or: work|home)": "任意看板（或：work|home）"
    }
  },
  "ja": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Trello に接続（タスクボードウィジェットと「Trello カードの期限」ルール用）",
      "s.trello.hint": "読み取り専用：エージェントは、タスクボードウィジェットまたは有効なルールが使っている間だけ、あなたに割り当てられた未完了のカードを 5 分ごとに読み取り、Trello では何も変更しません。自分の Power-Up の API キーと読み取り専用トークンを貼り付けてください。これらは書き込み専用です：このページで再び表示されることはなく、送信先は api.trello.com だけで、電話やログには送られません。手順：docs/TRELLO.md。",
      "s.trello.key": "API キー",
      "s.trello.token": "トークン",
      "s.trello.removeKey": "保存したキーを削除",
      "s.trello.removeToken": "保存したトークンを削除",
      "w.trello.title": "タスクボード",
      "w.trello.turnOn": "設定 › 一般 で Trello をオンにしてください",
      "w.trello.none": "表示するカードはありません",
      "w.trello.overdue": "期限切れ {n} 件",
      "w.trello.opening": "PC で開いています…",
      "w.trello.openFailed": "カードを開けませんでした"
    },
    "catalog": {
      "Task board": "タスクボード",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "期限順の Trello カード：期限切れ、今日、近日中のものを、ボード・リスト・ラベル付きで表示（読み取り専用。Trello の API キーとトークンが必要。docs/TRELLO.md を参照）。",
      "Boards to show, by name, separated by commas (empty = all)": "表示するボード（名前をカンマ区切り、空 = すべて）",
      "Show cards marked done": "完了済みのカードを表示",
      "Show cards without a due date": "期限のないカードを表示",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "カードを PC で開く（タップするとコンピューターのブラウザーでカードを開きます）",
      "a Trello card is due (today or overdue)": "Trello カードの期限（今日または期限切れ）",
      "any board (or: work|home)": "任意のボード（または：work|home）"
    }
  },
  "ko": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Trello 연결 (작업 보드 위젯과 \"Trello 카드 마감\" 규칙용)",
      "s.trello.hint": "읽기 전용: 에이전트는 작업 보드 위젯이나 켜진 규칙이 사용하는 동안에만 5분마다 나에게 배정된 열린 카드를 읽으며, Trello에서 아무것도 바꾸지 않습니다. 직접 만든 Power-Up의 API 키와 읽기 전용 토큰을 붙여 넣으세요. 이 값들은 쓰기 전용입니다: 이 페이지에 다시 표시되지 않으며, api.trello.com으로만 전송되고 휴대폰이나 로그로는 절대 가지 않습니다. 단계별 안내: docs/TRELLO.md.",
      "s.trello.key": "API 키",
      "s.trello.token": "토큰",
      "s.trello.removeKey": "저장된 키 제거",
      "s.trello.removeToken": "저장된 토큰 제거",
      "w.trello.title": "작업 보드",
      "w.trello.turnOn": "설정 › 일반에서 Trello를 켜세요",
      "w.trello.none": "표시할 카드가 없습니다",
      "w.trello.overdue": "기한 지남 {n}",
      "w.trello.opening": "PC에서 여는 중…",
      "w.trello.openFailed": "카드를 열 수 없습니다"
    },
    "catalog": {
      "Task board": "작업 보드",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "마감일순 Trello 카드: 기한 지남, 오늘, 다가오는 카드를 보드·목록·라벨과 함께 표시 (읽기 전용, Trello API 키와 토큰 필요, docs/TRELLO.md 참고).",
      "Boards to show, by name, separated by commas (empty = all)": "표시할 보드, 이름으로, 쉼표로 구분 (비우면 전체)",
      "Show cards marked done": "완료로 표시된 카드 표시",
      "Show cards without a due date": "마감일 없는 카드 표시",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "PC에서 카드 열기 (탭하면 컴퓨터 브라우저에서 카드가 열림)",
      "a Trello card is due (today or overdue)": "Trello 카드 마감 (오늘 또는 기한 지남)",
      "any board (or: work|home)": "모든 보드 (또는: work|home)"
    }
  },
  "id": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Hubungkan Trello (untuk widget Papan tugas dan aturan \"kartu Trello jatuh tempo\")",
      "s.trello.hint": "Hanya baca: agen membaca kartu terbuka yang ditugaskan kepada Anda setiap 5 menit, hanya selama widget Papan tugas atau aturan aktif memakainya, dan tidak pernah mengubah apa pun di Trello. Tempel kunci API dari Power-Up milik Anda dan token hanya-baca. Keduanya hanya-tulis: halaman ini tidak pernah menampilkannya lagi, dan keduanya hanya dikirim ke api.trello.com, tidak pernah ke ponsel atau log. Langkah demi langkah: docs/TRELLO.md.",
      "s.trello.key": "Kunci API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Hapus kunci tersimpan",
      "s.trello.removeToken": "Hapus token tersimpan",
      "w.trello.title": "Papan tugas",
      "w.trello.turnOn": "Aktifkan Trello di Pengaturan › Umum",
      "w.trello.none": "Tidak ada kartu untuk ditampilkan",
      "w.trello.overdue": "{n} terlambat",
      "w.trello.opening": "Membuka di PC…",
      "w.trello.openFailed": "Kartu tidak dapat dibuka"
    },
    "catalog": {
      "Task board": "Papan tugas",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Kartu Trello Anda menurut tenggat: terlambat, hari ini, dan berikutnya, dengan papan, daftar, dan labelnya (hanya baca; perlu kunci API dan token Trello, lihat docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Papan yang ditampilkan, menurut nama, dipisahkan koma (kosong = semua)",
      "Show cards marked done": "Tampilkan kartu yang ditandai selesai",
      "Show cards without a due date": "Tampilkan kartu tanpa tenggat",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Buka kartu di PC (ketuk untuk membuka kartu di peramban komputer)",
      "a Trello card is due (today or overdue)": "kartu Trello jatuh tempo (hari ini atau terlambat)",
      "any board (or: work|home)": "papan apa pun (atau: kerja|rumah)"
    }
  },
  "th": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "เชื่อมต่อ Trello (สำหรับวิดเจ็ตบอร์ดงานและกฎ \"การ์ด Trello ถึงกำหนด\")",
      "s.trello.hint": "อ่านอย่างเดียว: เอเจนต์อ่านการ์ดที่เปิดอยู่ซึ่งมอบหมายให้คุณทุก 5 นาที เฉพาะตอนที่วิดเจ็ตบอร์ดงานหรือกฎที่เปิดอยู่ใช้งาน และไม่เปลี่ยนแปลงสิ่งใดใน Trello วางคีย์ API ของ Power-Up ของคุณเองและโทเค็นแบบอ่านอย่างเดียว ทั้งสองเป็นแบบเขียนอย่างเดียว: หน้านี้จะไม่แสดงอีก และจะส่งไปที่ api.trello.com เท่านั้น ไม่ไปที่โทรศัพท์หรือบันทึก ทีละขั้นตอน: docs/TRELLO.md",
      "s.trello.key": "คีย์ API",
      "s.trello.token": "โทเค็น",
      "s.trello.removeKey": "ลบคีย์ที่บันทึกไว้",
      "s.trello.removeToken": "ลบโทเค็นที่บันทึกไว้",
      "w.trello.title": "บอร์ดงาน",
      "w.trello.turnOn": "เปิด Trello ใน การตั้งค่า › ทั่วไป",
      "w.trello.none": "ไม่มีการ์ดที่จะแสดง",
      "w.trello.overdue": "เลยกำหนด {n}",
      "w.trello.opening": "กำลังเปิดบนพีซี…",
      "w.trello.openFailed": "เปิดการ์ดไม่ได้"
    },
    "catalog": {
      "Task board": "บอร์ดงาน",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "การ์ด Trello ของคุณตามวันครบกำหนด: เลยกำหนด วันนี้ และถัดไป พร้อมบอร์ด รายการ และป้ายกำกับ (อ่านอย่างเดียว ต้องมีคีย์ API และโทเค็นของ Trello ดู docs/TRELLO.md)",
      "Boards to show, by name, separated by commas (empty = all)": "บอร์ดที่จะแสดง ตามชื่อ คั่นด้วยจุลภาค (ว่าง = ทั้งหมด)",
      "Show cards marked done": "แสดงการ์ดที่ทำเครื่องหมายว่าเสร็จแล้ว",
      "Show cards without a due date": "แสดงการ์ดที่ไม่มีวันครบกำหนด",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "เปิดการ์ดบนพีซี (แตะเพื่อเปิดการ์ดในเบราว์เซอร์ของคอมพิวเตอร์)",
      "a Trello card is due (today or overdue)": "การ์ด Trello ถึงกำหนด (วันนี้หรือเลยกำหนด)",
      "any board (or: work|home)": "บอร์ดใดก็ได้ (หรือ: งาน|บ้าน)"
    }
  },
  "uk": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Підключити Trello (для віджета «Дошка завдань» і правила «строк картки Trello»)",
      "s.trello.hint": "Лише читання: агент кожні 5 хвилин читає відкриті картки, призначені вам, лише поки їх використовує віджет «Дошка завдань» або увімкнене правило, і нічого не змінює в Trello. Вставте API-ключ власного Power-Up і токен лише для читання. Вони лише для запису: ця сторінка більше їх не покаже, і вони йдуть лише на api.trello.com, ніколи на телефон чи в журнал. Покроково: docs/TRELLO.md.",
      "s.trello.key": "API-ключ",
      "s.trello.token": "Токен",
      "s.trello.removeKey": "Видалити збережений ключ",
      "s.trello.removeToken": "Видалити збережений токен",
      "w.trello.title": "Дошка завдань",
      "w.trello.turnOn": "Увімкніть Trello в Налаштування › Загальні",
      "w.trello.none": "Немає карток",
      "w.trello.overdue": "Прострочено: {n}",
      "w.trello.opening": "Відкривається на ПК…",
      "w.trello.openFailed": "Не вдалося відкрити картку"
    },
    "catalog": {
      "Task board": "Дошка завдань",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Ваші картки Trello за строком: прострочені, на сьогодні й найближчі, з дошкою, списком і мітками (лише читання; потрібні API-ключ і токен Trello, див. docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Які дошки показувати, за назвою, через кому (порожньо = усі)",
      "Show cards marked done": "Показувати картки, позначені як виконані",
      "Show cards without a due date": "Показувати картки без строку",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Відкривати картки на ПК (дотик відкриває картку в браузері комп'ютера)",
      "a Trello card is due (today or overdue)": "строк картки Trello (сьогодні або прострочена)",
      "any board (or: work|home)": "будь-яка дошка (або: робота|дім)"
    }
  },
  "hi": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Trello जोड़ें (कार्य बोर्ड विजेट और \"Trello कार्ड की नियत तारीख़\" नियम के लिए)",
      "s.trello.hint": "केवल पढ़ना: एजेंट हर 5 मिनट में आपको सौंपे गए खुले कार्ड पढ़ता है, केवल तब जब कोई कार्य बोर्ड विजेट या चालू नियम उनका उपयोग करे, और Trello में कभी कुछ नहीं बदलता। अपने Power-Up की API कुंजी और केवल-पढ़ने वाला टोकन चिपकाएँ। ये केवल लिखे जा सकते हैं: यह पेज इन्हें फिर कभी नहीं दिखाता, और ये केवल api.trello.com पर जाते हैं, फ़ोन या लॉग में कभी नहीं। चरण दर चरण: docs/TRELLO.md.",
      "s.trello.key": "API कुंजी",
      "s.trello.token": "टोकन",
      "s.trello.removeKey": "सहेजी गई कुंजी हटाएँ",
      "s.trello.removeToken": "सहेजा गया टोकन हटाएँ",
      "w.trello.title": "कार्य बोर्ड",
      "w.trello.turnOn": "सेटिंग्स › सामान्य में Trello चालू करें",
      "w.trello.none": "दिखाने के लिए कोई कार्ड नहीं",
      "w.trello.overdue": "{n} समय से पीछे",
      "w.trello.opening": "PC पर खुल रहा है…",
      "w.trello.openFailed": "कार्ड नहीं खुल सका"
    },
    "catalog": {
      "Task board": "कार्य बोर्ड",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "नियत तारीख़ के अनुसार आपके Trello कार्ड: समय से पीछे, आज और आगे के, उनके बोर्ड, सूची और लेबल के साथ (केवल पढ़ना; Trello API कुंजी और टोकन चाहिए, देखें docs/TRELLO.md)।",
      "Boards to show, by name, separated by commas (empty = all)": "दिखाने वाले बोर्ड, नाम से, अल्पविराम से अलग (खाली = सभी)",
      "Show cards marked done": "पूरे किए गए कार्ड दिखाएँ",
      "Show cards without a due date": "बिना नियत तारीख़ वाले कार्ड दिखाएँ",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "कार्ड PC पर खोलें (टैप करने पर कार्ड कंप्यूटर के ब्राउज़र में खुलता है)",
      "a Trello card is due (today or overdue)": "Trello कार्ड की नियत तारीख़ (आज या बीत चुकी)",
      "any board (or: work|home)": "कोई भी बोर्ड (या: काम|घर)"
    }
  },
  "cs": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "Připojit Trello (pro widget Nástěnka úkolů a pravidlo „karta v Trellu je splatná“)",
      "s.trello.hint": "Jen pro čtení: agent každých 5 minut načte otevřené karty přiřazené vám, jen dokud je používá widget Nástěnka úkolů nebo zapnuté pravidlo, a v Trellu nikdy nic nemění. Vložte klíč API vlastního Power-Upu a token jen pro čtení. Jsou jen pro zápis: tato stránka je už nikdy nezobrazí a jdou jen na api.trello.com, nikdy do telefonu ani do protokolu. Krok za krokem: docs/TRELLO.md.",
      "s.trello.key": "Klíč API",
      "s.trello.token": "Token",
      "s.trello.removeKey": "Odebrat uložený klíč",
      "s.trello.removeToken": "Odebrat uložený token",
      "w.trello.title": "Nástěnka úkolů",
      "w.trello.turnOn": "Zapněte Trello v Nastavení › Obecné",
      "w.trello.none": "Žádné karty k zobrazení",
      "w.trello.overdue": "Po termínu: {n}",
      "w.trello.opening": "Otevírá se na PC…",
      "w.trello.openFailed": "Kartu se nepodařilo otevřít"
    },
    "catalog": {
      "Task board": "Nástěnka úkolů",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "Vaše karty z Trella podle termínu: po termínu, dnes a brzy, s nástěnkou, seznamem a štítky (jen pro čtení; vyžaduje klíč API a token Trella, viz docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "Nástěnky k zobrazení, podle názvu, oddělené čárkami (prázdné = všechny)",
      "Show cards marked done": "Zobrazit karty označené jako hotové",
      "Show cards without a due date": "Zobrazit karty bez termínu",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "Otevírat karty na PC (klepnutí otevře kartu v prohlížeči počítače)",
      "a Trello card is due (today or overdue)": "karta v Trellu je splatná (dnes nebo po termínu)",
      "any board (or: work|home)": "jakákoli nástěnka (nebo: prace|doma)"
    }
  },
  "ar": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "ربط Trello (لأداة لوحة المهام وقاعدة \"حان موعد بطاقة Trello\")",
      "s.trello.hint": "للقراءة فقط: يقرأ الوكيل البطاقات المفتوحة المسندة إليك كل 5 دقائق، فقط ما دامت أداة لوحة المهام أو قاعدة مفعّلة تستخدمها، ولا يغيّر أي شيء في Trello. الصق مفتاح API لـ Power-Up خاص بك ورمزًا للقراءة فقط. هما للكتابة فقط: لن تعرضهما هذه الصفحة مجددًا، ولا يذهبان إلا إلى api.trello.com، ولا يصلان أبدًا إلى الهاتف أو السجل. خطوة بخطوة: docs/TRELLO.md.",
      "s.trello.key": "مفتاح API",
      "s.trello.token": "الرمز",
      "s.trello.removeKey": "إزالة المفتاح المحفوظ",
      "s.trello.removeToken": "إزالة الرمز المحفوظ",
      "w.trello.title": "لوحة المهام",
      "w.trello.turnOn": "فعّل Trello من الإعدادات › عام",
      "w.trello.none": "لا توجد بطاقات لعرضها",
      "w.trello.overdue": "{n} متأخرة",
      "w.trello.opening": "جارٍ الفتح على الكمبيوتر…",
      "w.trello.openFailed": "تعذّر فتح البطاقة"
    },
    "catalog": {
      "Task board": "لوحة المهام",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "بطاقات Trello الخاصة بك حسب الموعد: المتأخرة واليوم والقادمة، مع لوحتها وقائمتها وتسمياتها (للقراءة فقط؛ تحتاج إلى مفتاح API ورمز من Trello، راجع docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "اللوحات المعروضة، بالاسم، مفصولة بفواصل (فارغ = الكل)",
      "Show cards marked done": "عرض البطاقات المعلَّمة كمنجزة",
      "Show cards without a due date": "عرض البطاقات بلا موعد",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "فتح البطاقات على الكمبيوتر (لمسة تفتح البطاقة في متصفح الكمبيوتر)",
      "a Trello card is due (today or overdue)": "حان موعد بطاقة Trello (اليوم أو متأخرة)",
      "any board (or: work|home)": "أي لوحة (أو: عمل|منزل)"
    }
  },
  "zh-Hant": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "連接 Trello（用於任務看板小工具和「Trello 卡片到期」規則）",
      "s.trello.hint": "唯讀：代理程式每 5 分鐘讀取一次指派給你的未封存卡片，僅在任務看板小工具或已啟用的規則使用時讀取，且從不變更 Trello 中的任何內容。貼上你自己的 Power-Up 的 API 金鑰和一個唯讀權杖。它們只能寫入：此頁面不會再顯示它們，它們只傳送到 api.trello.com，絕不會傳送到手機或寫入記錄。逐步說明：docs/TRELLO.md。",
      "s.trello.key": "API 金鑰",
      "s.trello.token": "權杖",
      "s.trello.removeKey": "移除已儲存的金鑰",
      "s.trello.removeToken": "移除已儲存的權杖",
      "w.trello.title": "任務看板",
      "w.trello.turnOn": "請在 設定 › 一般 中開啟 Trello",
      "w.trello.none": "沒有可顯示的卡片",
      "w.trello.overdue": "{n} 張逾期",
      "w.trello.opening": "正在電腦上開啟…",
      "w.trello.openFailed": "無法開啟卡片"
    },
    "catalog": {
      "Task board": "任務看板",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "依截止日期列出你的 Trello 卡片：逾期、今天和即將到期，附上所在看板、清單和標籤（唯讀；需要 Trello API 金鑰和權杖，請參閱 docs/TRELLO.md）。",
      "Boards to show, by name, separated by commas (empty = all)": "要顯示的看板，依名稱，以逗號分隔（留空 = 全部）",
      "Show cards marked done": "顯示已標記為完成的卡片",
      "Show cards without a due date": "顯示沒有截止日期的卡片",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "在電腦上開啟卡片（輕觸即在電腦的瀏覽器中開啟卡片）",
      "a Trello card is due (today or overdue)": "Trello 卡片到期（今天或已逾期）",
      "any board (or: work|home)": "任何看板（或：work|home）"
    }
  },
  "fa": {
    "strings": {
      "s.trello.title": "Trello",
      "s.trello.enable": "اتصال Trello (برای ویجت تابلو کارها و قاعده «موعد یک کارت Trello سر برسد»)",
      "s.trello.hint": "فقط خواندنی: ایجنت کارت‌های باز واگذارشده به شما را هر ۵ دقیقه و فقط زمانی که ویجت تابلو کارها یا یک قاعده فعال از آن‌ها استفاده کند می‌خواند و هرگز تغییری در Trello نمی‌دهد. کلید API یک Power-Up خودتان و یک توکن فقط-خواندنی را بچسبانید. فقط قابل نوشتن هستند و فقط به api.trello.com فرستاده می‌شوند، هرگز به گوشی یا گزارش‌ها نمی‌روند. راهنمای گام‌به‌گام: docs/TRELLO.md.",
      "s.trello.key": "کلید API",
      "s.trello.token": "توکن",
      "s.trello.removeKey": "حذف کلید ذخیره‌شده",
      "s.trello.removeToken": "حذف توکن ذخیره‌شده",
      "w.trello.title": "تابلو کارها",
      "w.trello.turnOn": "Trello را در تنظیمات › عمومی روشن کنید",
      "w.trello.none": "کارتی برای نمایش نیست",
      "w.trello.overdue": "{n} عقب‌افتاده",
      "w.trello.opening": "در حال باز کردن روی رایانه…",
      "w.trello.openFailed": "کارت باز نشد"
    },
    "catalog": {
      "Task board": "تابلو کارها",
      "Your Trello cards by due date: overdue, today and next, with their board, list and labels (read-only; needs a Trello API key and token, see docs/TRELLO.md).": "کارت‌های Trello شما به ترتیب سررسید: عقب‌افتاده، امروز و بعدی، همراه با تابلو، فهرست و برچسب‌هایشان (فقط خواندنی؛ نیازمند کلید API و توکن Trello، ببینید docs/TRELLO.md).",
      "Boards to show, by name, separated by commas (empty = all)": "تابلوهای نمایشی، با نام و جداشده با کاما (خالی = همه)",
      "Show cards marked done": "نمایش کارت‌های انجام‌شده",
      "Show cards without a due date": "نمایش کارت‌های بدون سررسید",
      "Open cards on the PC (a tap opens the card in the computer's browser)": "باز کردن کارت‌ها در رایانه (با ضربه در مرورگر رایانه باز می‌شود)",
      "a Trello card is due (today or overdue)": "موعد یک کارت Trello سر برسد (امروز یا عقب‌افتاده)",
      "any board (or: work|home)": "هر تابلویی (یا: کار|خانه)"
    }
  }
}));
