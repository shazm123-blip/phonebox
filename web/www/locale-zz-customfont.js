// PhoneBox interface translations for the custom font (Appearance › Font › Custom font, #1405). See docs/DEVELOPMENT.md for
// the locale checks. Loads after locale-zz-night.js and uses its deep merge (check-release.py parses the literal below).
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "en": {
    "strings": {
      "s.display.customFontUpload": "Choose a font file…",
      "s.display.customFontHint": "A TTF, OTF or WOFF2 font file of your own (up to 4 MB). It is saved at once and shared by every place where Font is Custom font. A variable font brings all its weights; with any other, bold is drawn from the one weight.",
      "s.display.customFontNone": "No font file yet: the original font is used.",
      "s.display.customFontSaved": "Font saved.",
      "s.display.customFontRemoved": "Font removed.",
      "s.display.customFontInstalled": "Installed fonts…",
      "s.display.customFontSearch": "Search installed fonts",
      "s.display.customFontInstalledHint": "The fonts installed on this computer. One file is sent per family: a variable font with all its weights, otherwise the regular face only.",
      "s.display.customFontVariable": "Variable",
      "s.display.customFontTooLarge": "Larger than 4 MB",
      "s.display.customFontCollection": "Font collection (.ttc), not supported",
      "s.display.customFontNoMatch": "No font matches.",
      "s.display.customFontDenied": "The browser did not share the installed fonts. Choose a font file instead.",
      "s.display.customFontNormal": "Normal text weight",
      "s.display.customFontBold": "Bold text weight",
      "s.display.customFontWeightsHint": "The panel draws its normal and bold text at these weights of the font, and the weights in between in proportion. Saved with the other settings, for this font file."
    }
  },
  "tr": {
    "strings": {
      "s.display.customFontUpload": "Bir yazı tipi dosyası seç…",
      "s.display.customFontHint": "Kendi TTF, OTF veya WOFF2 yazı tipi dosyanız (en fazla 4 MB). Hemen kaydedilir ve Yazı tipi olarak Özel yazı tipi seçilen her yerde aynı dosya kullanılır. Değişken bir yazı tipi tüm kalınlıklarını getirir; diğerlerinde kalın yazı tek kalınlıktan çizilir.",
      "s.display.customFontNone": "Henüz yazı tipi dosyası yok: özgün yazı tipi kullanılır.",
      "s.display.customFontSaved": "Yazı tipi kaydedildi.",
      "s.display.customFontRemoved": "Yazı tipi kaldırıldı.",
      "s.display.customFontInstalled": "Yüklü yazı tipleri…",
      "s.display.customFontSearch": "Yüklü yazı tiplerinde ara",
      "s.display.customFontInstalledHint": "Bu bilgisayarda yüklü yazı tipleri. Her aileden tek dosya gönderilir: değişken yazı tipi tüm kalınlıklarıyla, diğerlerinde yalnızca normal yüz.",
      "s.display.customFontVariable": "Değişken",
      "s.display.customFontTooLarge": "4 MB’tan büyük",
      "s.display.customFontCollection": "Yazı tipi koleksiyonu (.ttc), desteklenmiyor",
      "s.display.customFontNoMatch": "Eşleşen yazı tipi yok.",
      "s.display.customFontDenied": "Tarayıcı yüklü yazı tiplerini paylaşmadı. Bunun yerine bir yazı tipi dosyası seçin.",
      "s.display.customFontNormal": "Normal metin kalınlığı",
      "s.display.customFontBold": "Kalın metin kalınlığı",
      "s.display.customFontWeightsHint": "Panel normal ve kalın metni yazı tipinin bu kalınlıklarıyla çizer; aradaki kalınlıklar orantılı olarak izler. Diğer ayarlarla birlikte, bu yazı tipi dosyası için kaydedilir."
    },
    "catalog": {
      "Custom font": "Özel yazı tipi"
    }
  },
  "de": {
    "strings": {
      "s.display.customFontUpload": "Schriftdatei auswählen…",
      "s.display.customFontHint": "Eine eigene Schriftdatei im Format TTF, OTF oder WOFF2 (bis 4 MB). Sie wird sofort gespeichert und überall verwendet, wo als Schriftart „Eigene Schriftart“ gewählt ist. Eine variable Schrift bringt alle ihre Stärken mit; bei jeder anderen wird Fett aus der einen Stärke gezeichnet.",
      "s.display.customFontNone": "Noch keine Schriftdatei: Die ursprüngliche Schriftart wird verwendet.",
      "s.display.customFontSaved": "Schriftart gespeichert.",
      "s.display.customFontRemoved": "Schriftart entfernt.",
      "s.display.customFontInstalled": "Installierte Schriften…",
      "s.display.customFontSearch": "Installierte Schriften durchsuchen",
      "s.display.customFontInstalledHint": "Die auf diesem Computer installierten Schriften. Pro Familie wird eine Datei gesendet: eine variable Schrift mit allen Stärken, sonst nur der normale Schnitt.",
      "s.display.customFontVariable": "Variabel",
      "s.display.customFontTooLarge": "Größer als 4 MB",
      "s.display.customFontCollection": "Schriftsammlung (.ttc), nicht unterstützt",
      "s.display.customFontNoMatch": "Keine passende Schrift.",
      "s.display.customFontDenied": "Der Browser hat die installierten Schriften nicht freigegeben. Wählen Sie stattdessen eine Schriftdatei.",
      "s.display.customFontNormal": "Stärke für normalen Text",
      "s.display.customFontBold": "Stärke für fetten Text",
      "s.display.customFontWeightsHint": "Das Panel zeichnet normalen und fetten Text in diesen Stärken der Schrift, die Stärken dazwischen anteilig. Wird mit den anderen Einstellungen gespeichert, für diese Schriftdatei."
    },
    "catalog": {
      "Custom font": "Eigene Schriftart"
    }
  },
  "fr": {
    "strings": {
      "s.display.customFontUpload": "Choisir un fichier de police…",
      "s.display.customFontHint": "Un fichier de police à vous, au format TTF, OTF ou WOFF2 (4 Mo max.). Il est enregistré tout de suite et sert partout où la police choisie est « Police personnalisée ». Une police variable apporte toutes ses graisses ; avec une autre, le gras est dessiné à partir de la seule graisse disponible.",
      "s.display.customFontNone": "Pas encore de fichier de police : la police d’origine est utilisée.",
      "s.display.customFontSaved": "Police enregistrée.",
      "s.display.customFontRemoved": "Police supprimée.",
      "s.display.customFontInstalled": "Polices installées…",
      "s.display.customFontSearch": "Rechercher dans les polices installées",
      "s.display.customFontInstalledHint": "Les polices installées sur cet ordinateur. Un seul fichier est envoyé par famille : une police variable avec toutes ses graisses, sinon uniquement le style normal.",
      "s.display.customFontVariable": "Variable",
      "s.display.customFontTooLarge": "Plus de 4 Mo",
      "s.display.customFontCollection": "Collection de polices (.ttc), non prise en charge",
      "s.display.customFontNoMatch": "Aucune police ne correspond.",
      "s.display.customFontDenied": "Le navigateur n’a pas partagé les polices installées. Choisissez plutôt un fichier de police.",
      "s.display.customFontNormal": "Graisse du texte normal",
      "s.display.customFontBold": "Graisse du texte gras",
      "s.display.customFontWeightsHint": "Le panneau dessine son texte normal et gras avec ces graisses de la police, et les graisses intermédiaires en proportion. Enregistré avec les autres réglages, pour ce fichier de police."
    },
    "catalog": {
      "Custom font": "Police personnalisée"
    }
  },
  "es": {
    "strings": {
      "s.display.customFontUpload": "Elegir un archivo de fuente…",
      "s.display.customFontHint": "Un archivo de fuente propio en formato TTF, OTF o WOFF2 (hasta 4 MB). Se guarda al momento y se usa en todos los sitios donde la fuente elegida es «Fuente personalizada». Una fuente variable trae todos sus grosores; con cualquier otra, la negrita se dibuja a partir del único grosor.",
      "s.display.customFontNone": "Aún no hay archivo de fuente: se usa la fuente original.",
      "s.display.customFontSaved": "Fuente guardada.",
      "s.display.customFontRemoved": "Fuente eliminada.",
      "s.display.customFontInstalled": "Fuentes instaladas…",
      "s.display.customFontSearch": "Buscar en las fuentes instaladas",
      "s.display.customFontInstalledHint": "Las fuentes instaladas en este ordenador. Se envía un archivo por familia: una fuente variable con todos sus grosores; en las demás, solo el estilo normal.",
      "s.display.customFontVariable": "Variable",
      "s.display.customFontTooLarge": "Más de 4 MB",
      "s.display.customFontCollection": "Colección de fuentes (.ttc), no compatible",
      "s.display.customFontNoMatch": "Ninguna fuente coincide.",
      "s.display.customFontDenied": "El navegador no compartió las fuentes instaladas. Elige un archivo de fuente en su lugar.",
      "s.display.customFontNormal": "Grosor del texto normal",
      "s.display.customFontBold": "Grosor del texto en negrita",
      "s.display.customFontWeightsHint": "El panel dibuja su texto normal y en negrita con estos grosores de la fuente, y los intermedios en proporción. Se guarda con los demás ajustes, para este archivo de fuente."
    },
    "catalog": {
      "Custom font": "Fuente personalizada"
    }
  },
  "it": {
    "strings": {
      "s.display.customFontUpload": "Scegli un file di carattere…",
      "s.display.customFontHint": "Un tuo file di carattere in formato TTF, OTF o WOFF2 (fino a 4 MB). Viene salvato subito e usato ovunque il carattere scelto sia «Carattere personalizzato». Un carattere variabile porta con sé tutti i suoi pesi; con gli altri il grassetto viene disegnato a partire dall’unico peso.",
      "s.display.customFontNone": "Nessun file di carattere: viene usato il carattere originale.",
      "s.display.customFontSaved": "Carattere salvato.",
      "s.display.customFontRemoved": "Carattere rimosso.",
      "s.display.customFontInstalled": "Font installati…",
      "s.display.customFontSearch": "Cerca tra i font installati",
      "s.display.customFontInstalledHint": "I font installati su questo computer. Viene inviato un solo file per famiglia: un font variabile con tutti i suoi pesi, altrimenti solo lo stile normale.",
      "s.display.customFontVariable": "Variabile",
      "s.display.customFontTooLarge": "Più di 4 MB",
      "s.display.customFontCollection": "Raccolta di font (.ttc), non supportata",
      "s.display.customFontNoMatch": "Nessun font corrisponde.",
      "s.display.customFontDenied": "Il browser non ha condiviso i font installati. Scegli invece un file di font.",
      "s.display.customFontNormal": "Peso del testo normale",
      "s.display.customFontBold": "Peso del testo in grassetto",
      "s.display.customFontWeightsHint": "Il pannello disegna il testo normale e in grassetto con questi pesi del font, e i pesi intermedi in proporzione. Salvato con le altre impostazioni, per questo file di font."
    },
    "catalog": {
      "Custom font": "Carattere personalizzato"
    }
  },
  "pt": {
    "strings": {
      "s.display.customFontUpload": "Escolher um ficheiro de tipo de letra…",
      "s.display.customFontHint": "Um ficheiro de tipo de letra seu, em formato TTF, OTF ou WOFF2 (até 4 MB). É guardado de imediato e usado em todos os locais onde o tipo de letra escolhido é «Tipo de letra personalizado». Um tipo de letra variável traz todas as suas espessuras; com qualquer outro, o negrito é desenhado a partir da única espessura.",
      "s.display.customFontNone": "Ainda não há ficheiro de tipo de letra: é usado o tipo de letra original.",
      "s.display.customFontSaved": "Tipo de letra guardado.",
      "s.display.customFontRemoved": "Tipo de letra removido.",
      "s.display.customFontInstalled": "Tipos de letra instalados…",
      "s.display.customFontSearch": "Procurar nos tipos de letra instalados",
      "s.display.customFontInstalledHint": "Os tipos de letra instalados neste computador. É enviado um ficheiro por família: um tipo de letra variável com todas as espessuras; nos restantes, apenas o estilo normal.",
      "s.display.customFontVariable": "Variável",
      "s.display.customFontTooLarge": "Mais de 4 MB",
      "s.display.customFontCollection": "Coleção de tipos de letra (.ttc), não suportada",
      "s.display.customFontNoMatch": "Nenhum tipo de letra corresponde.",
      "s.display.customFontDenied": "O navegador não partilhou os tipos de letra instalados. Escolha antes um ficheiro de tipo de letra.",
      "s.display.customFontNormal": "Espessura do texto normal",
      "s.display.customFontBold": "Espessura do texto em negrito",
      "s.display.customFontWeightsHint": "O painel desenha o texto normal e em negrito com estas espessuras do tipo de letra, e as intermédias em proporção. Guardado com as outras definições, para este ficheiro de tipo de letra."
    },
    "catalog": {
      "Custom font": "Tipo de letra personalizado"
    }
  },
  "pt-BR": {
    "strings": {
      "s.display.customFontUpload": "Escolher um arquivo de fonte…",
      "s.display.customFontHint": "Um arquivo de fonte seu, em formato TTF, OTF ou WOFF2 (até 4 MB). Ele é salvo na hora e usado em todos os lugares em que a fonte escolhida é “Fonte personalizada”. Uma fonte variável traz todos os seus pesos; com qualquer outra, o negrito é desenhado a partir do único peso.",
      "s.display.customFontNone": "Ainda não há arquivo de fonte: a fonte original é usada.",
      "s.display.customFontSaved": "Fonte salva.",
      "s.display.customFontRemoved": "Fonte removida.",
      "s.display.customFontInstalled": "Fontes instaladas…",
      "s.display.customFontSearch": "Buscar nas fontes instaladas",
      "s.display.customFontInstalledHint": "As fontes instaladas neste computador. Um arquivo é enviado por família: uma fonte variável com todos os pesos; nas demais, apenas o estilo normal.",
      "s.display.customFontVariable": "Variável",
      "s.display.customFontTooLarge": "Maior que 4 MB",
      "s.display.customFontCollection": "Coleção de fontes (.ttc), não compatível",
      "s.display.customFontNoMatch": "Nenhuma fonte corresponde.",
      "s.display.customFontDenied": "O navegador não compartilhou as fontes instaladas. Escolha um arquivo de fonte.",
      "s.display.customFontNormal": "Peso do texto normal",
      "s.display.customFontBold": "Peso do texto em negrito",
      "s.display.customFontWeightsHint": "O painel desenha o texto normal e em negrito com estes pesos da fonte, e os pesos intermediários em proporção. Salvo com as outras configurações, para este arquivo de fonte."
    },
    "catalog": {
      "Custom font": "Fonte personalizada"
    }
  },
  "ro": {
    "strings": {
      "s.display.customFontUpload": "Alege un fișier de font…",
      "s.display.customFontHint": "Un fișier de font propriu, în format TTF, OTF sau WOFF2 (până la 4 MB). Este salvat imediat și folosit oriunde fontul ales este „Font personalizat”. Un font variabil aduce toate grosimile sale; cu oricare altul, textul aldin este desenat din singura grosime.",
      "s.display.customFontNone": "Încă nu există un fișier de font: se folosește fontul original.",
      "s.display.customFontSaved": "Font salvat.",
      "s.display.customFontRemoved": "Font eliminat.",
      "s.display.customFontInstalled": "Fonturi instalate…",
      "s.display.customFontSearch": "Caută în fonturile instalate",
      "s.display.customFontInstalledHint": "Fonturile instalate pe acest computer. Se trimite un singur fișier pentru fiecare familie: un font variabil cu toate grosimile, altfel doar stilul normal.",
      "s.display.customFontVariable": "Variabil",
      "s.display.customFontTooLarge": "Mai mare de 4 MB",
      "s.display.customFontCollection": "Colecție de fonturi (.ttc), neacceptată",
      "s.display.customFontNoMatch": "Niciun font nu se potrivește.",
      "s.display.customFontDenied": "Browserul nu a partajat fonturile instalate. Alegeți în schimb un fișier de font.",
      "s.display.customFontNormal": "Grosimea textului normal",
      "s.display.customFontBold": "Grosimea textului îngroșat",
      "s.display.customFontWeightsHint": "Panoul desenează textul normal și cel îngroșat cu aceste grosimi ale fontului, iar grosimile intermediare proporțional. Se salvează cu celelalte setări, pentru acest fișier de font."
    },
    "catalog": {
      "Custom font": "Font personalizat"
    }
  },
  "nl": {
    "strings": {
      "s.display.customFontUpload": "Kies een lettertypebestand…",
      "s.display.customFontHint": "Een eigen lettertypebestand in TTF-, OTF- of WOFF2-formaat (tot 4 MB). Het wordt meteen opgeslagen en gebruikt op elke plek waar als lettertype ‘Eigen lettertype’ is gekozen. Een variabel lettertype brengt al zijn diktes mee; bij elk ander wordt vet getekend vanuit de ene dikte.",
      "s.display.customFontNone": "Nog geen lettertypebestand: het oorspronkelijke lettertype wordt gebruikt.",
      "s.display.customFontSaved": "Lettertype opgeslagen.",
      "s.display.customFontRemoved": "Lettertype verwijderd.",
      "s.display.customFontInstalled": "Geïnstalleerde lettertypen…",
      "s.display.customFontSearch": "Zoeken in geïnstalleerde lettertypen",
      "s.display.customFontInstalledHint": "De lettertypen die op deze computer zijn geïnstalleerd. Per familie wordt één bestand verzonden: een variabel lettertype met alle diktes, anders alleen de normale stijl.",
      "s.display.customFontVariable": "Variabel",
      "s.display.customFontTooLarge": "Groter dan 4 MB",
      "s.display.customFontCollection": "Lettertypeverzameling (.ttc), niet ondersteund",
      "s.display.customFontNoMatch": "Geen lettertype gevonden.",
      "s.display.customFontDenied": "De browser heeft de geïnstalleerde lettertypen niet gedeeld. Kies in plaats daarvan een lettertypebestand.",
      "s.display.customFontNormal": "Dikte van normale tekst",
      "s.display.customFontBold": "Dikte van vette tekst",
      "s.display.customFontWeightsHint": "Het paneel tekent normale en vette tekst in deze diktes van het lettertype, en de diktes daartussen naar verhouding. Opgeslagen met de andere instellingen, voor dit lettertypebestand."
    },
    "catalog": {
      "Custom font": "Eigen lettertype"
    }
  },
  "pl": {
    "strings": {
      "s.display.customFontUpload": "Wybierz plik czcionki…",
      "s.display.customFontHint": "Własny plik czcionki w formacie TTF, OTF lub WOFF2 (do 4 MB). Jest zapisywany od razu i używany wszędzie tam, gdzie jako czcionkę wybrano „Własna czcionka”. Czcionka zmienna zawiera wszystkie swoje grubości; przy każdej innej pogrubienie jest rysowane z jednej grubości.",
      "s.display.customFontNone": "Nie ma jeszcze pliku czcionki: używana jest czcionka oryginalna.",
      "s.display.customFontSaved": "Czcionka zapisana.",
      "s.display.customFontRemoved": "Czcionka usunięta.",
      "s.display.customFontInstalled": "Zainstalowane czcionki…",
      "s.display.customFontSearch": "Szukaj w zainstalowanych czcionkach",
      "s.display.customFontInstalledHint": "Czcionki zainstalowane na tym komputerze. Z każdej rodziny wysyłany jest jeden plik: czcionka zmienna ze wszystkimi grubościami, w pozostałych tylko odmiana zwykła.",
      "s.display.customFontVariable": "Zmienna",
      "s.display.customFontTooLarge": "Większa niż 4 MB",
      "s.display.customFontCollection": "Kolekcja czcionek (.ttc), nieobsługiwana",
      "s.display.customFontNoMatch": "Brak pasujących czcionek.",
      "s.display.customFontDenied": "Przeglądarka nie udostępniła zainstalowanych czcionek. Wybierz zamiast tego plik czcionki.",
      "s.display.customFontNormal": "Grubość zwykłego tekstu",
      "s.display.customFontBold": "Grubość pogrubionego tekstu",
      "s.display.customFontWeightsHint": "Panel rysuje zwykły i pogrubiony tekst tymi grubościami czcionki, a grubości pośrednie proporcjonalnie. Zapisywane z pozostałymi ustawieniami, dla tego pliku czcionki."
    },
    "catalog": {
      "Custom font": "Własna czcionka"
    }
  },
  "ru": {
    "strings": {
      "s.display.customFontUpload": "Выбрать файл шрифта…",
      "s.display.customFontHint": "Ваш собственный файл шрифта в формате TTF, OTF или WOFF2 (до 4 МБ). Он сохраняется сразу и используется везде, где выбран шрифт «Свой шрифт». Вариативный шрифт содержит все свои начертания; у любого другого полужирный рисуется из единственного начертания.",
      "s.display.customFontNone": "Файла шрифта пока нет: используется исходный шрифт.",
      "s.display.customFontSaved": "Шрифт сохранён.",
      "s.display.customFontRemoved": "Шрифт удалён.",
      "s.display.customFontInstalled": "Установленные шрифты…",
      "s.display.customFontSearch": "Поиск по установленным шрифтам",
      "s.display.customFontInstalledHint": "Шрифты, установленные на этом компьютере. От каждого семейства отправляется один файл: вариативный шрифт со всеми начертаниями по толщине, иначе только обычное начертание.",
      "s.display.customFontVariable": "Вариативный",
      "s.display.customFontTooLarge": "Больше 4 МБ",
      "s.display.customFontCollection": "Коллекция шрифтов (.ttc), не поддерживается",
      "s.display.customFontNoMatch": "Подходящих шрифтов нет.",
      "s.display.customFontDenied": "Браузер не предоставил установленные шрифты. Выберите файл шрифта.",
      "s.display.customFontNormal": "Толщина обычного текста",
      "s.display.customFontBold": "Толщина жирного текста",
      "s.display.customFontWeightsHint": "Панель рисует обычный и жирный текст этими толщинами шрифта, а промежуточные — пропорционально. Сохраняется вместе с остальными настройками, для этого файла шрифта."
    },
    "catalog": {
      "Custom font": "Свой шрифт"
    }
  },
  "el": {
    "strings": {
      "s.display.customFontUpload": "Επιλογή αρχείου γραμματοσειράς…",
      "s.display.customFontHint": "Ένα δικό σας αρχείο γραμματοσειράς σε μορφή TTF, OTF ή WOFF2 (έως 4 MB). Αποθηκεύεται αμέσως και χρησιμοποιείται παντού όπου η γραμματοσειρά είναι «Προσαρμοσμένη γραμματοσειρά». Μια μεταβλητή γραμματοσειρά φέρνει όλα τα βάρη της· σε κάθε άλλη, τα έντονα σχεδιάζονται από το ένα βάρος.",
      "s.display.customFontNone": "Δεν υπάρχει ακόμη αρχείο γραμματοσειράς: χρησιμοποιείται η αρχική γραμματοσειρά.",
      "s.display.customFontSaved": "Η γραμματοσειρά αποθηκεύτηκε.",
      "s.display.customFontRemoved": "Η γραμματοσειρά αφαιρέθηκε.",
      "s.display.customFontInstalled": "Εγκατεστημένες γραμματοσειρές…",
      "s.display.customFontSearch": "Αναζήτηση στις εγκατεστημένες γραμματοσειρές",
      "s.display.customFontInstalledHint": "Οι γραμματοσειρές που είναι εγκατεστημένες σε αυτόν τον υπολογιστή. Αποστέλλεται ένα αρχείο ανά οικογένεια: μια μεταβλητή γραμματοσειρά με όλα τα βάρη της, αλλιώς μόνο το κανονικό στυλ.",
      "s.display.customFontVariable": "Μεταβλητή",
      "s.display.customFontTooLarge": "Μεγαλύτερη από 4 MB",
      "s.display.customFontCollection": "Συλλογή γραμματοσειρών (.ttc), δεν υποστηρίζεται",
      "s.display.customFontNoMatch": "Καμία γραμματοσειρά δεν ταιριάζει.",
      "s.display.customFontDenied": "Το πρόγραμμα περιήγησης δεν κοινοποίησε τις εγκατεστημένες γραμματοσειρές. Επιλέξτε ένα αρχείο γραμματοσειράς.",
      "s.display.customFontNormal": "Βάρος κανονικού κειμένου",
      "s.display.customFontBold": "Βάρος έντονου κειμένου",
      "s.display.customFontWeightsHint": "Ο πίνακας σχεδιάζει το κανονικό και το έντονο κείμενο με αυτά τα βάρη της γραμματοσειράς, και τα ενδιάμεσα αναλογικά. Αποθηκεύεται με τις άλλες ρυθμίσεις, για αυτό το αρχείο γραμματοσειράς."
    },
    "catalog": {
      "Custom font": "Προσαρμοσμένη γραμματοσειρά"
    }
  },
  "vi": {
    "strings": {
      "s.display.customFontUpload": "Chọn tệp phông chữ…",
      "s.display.customFontHint": "Tệp phông chữ của riêng bạn ở định dạng TTF, OTF hoặc WOFF2 (tối đa 4 MB). Tệp được lưu ngay và dùng ở mọi nơi chọn phông chữ là “Phông chữ tùy chỉnh”. Phông chữ biến thiên có sẵn mọi độ đậm; với các phông khác, chữ đậm được vẽ từ một độ đậm duy nhất.",
      "s.display.customFontNone": "Chưa có tệp phông chữ: phông chữ gốc được dùng.",
      "s.display.customFontSaved": "Đã lưu phông chữ.",
      "s.display.customFontRemoved": "Đã xóa phông chữ.",
      "s.display.customFontInstalled": "Phông chữ đã cài đặt…",
      "s.display.customFontSearch": "Tìm trong phông chữ đã cài đặt",
      "s.display.customFontInstalledHint": "Các phông chữ đã cài đặt trên máy tính này. Mỗi họ phông gửi một tệp: phông biến thiên với mọi độ đậm, còn lại chỉ kiểu thường.",
      "s.display.customFontVariable": "Biến thiên",
      "s.display.customFontTooLarge": "Lớn hơn 4 MB",
      "s.display.customFontCollection": "Bộ sưu tập phông (.ttc), không được hỗ trợ",
      "s.display.customFontNoMatch": "Không có phông chữ nào khớp.",
      "s.display.customFontDenied": "Trình duyệt không chia sẻ các phông chữ đã cài đặt. Hãy chọn một tệp phông chữ.",
      "s.display.customFontNormal": "Độ đậm chữ thường",
      "s.display.customFontBold": "Độ đậm chữ đậm",
      "s.display.customFontWeightsHint": "Bảng điều khiển vẽ chữ thường và chữ đậm bằng các độ đậm này của phông, các độ đậm ở giữa theo tỷ lệ. Được lưu cùng các cài đặt khác, cho tệp phông này."
    },
    "catalog": {
      "Custom font": "Phông chữ tùy chỉnh"
    }
  },
  "zh": {
    "strings": {
      "s.display.customFontUpload": "选择字体文件…",
      "s.display.customFontHint": "您自己的 TTF、OTF 或 WOFF2 字体文件（最大 4 MB）。文件会立即保存，并用于所有将字体设为“自定义字体”的位置。可变字体自带全部字重；其他字体的粗体由单一字重绘制而成。",
      "s.display.customFontNone": "尚无字体文件：使用原始字体。",
      "s.display.customFontSaved": "字体已保存。",
      "s.display.customFontRemoved": "字体已移除。",
      "s.display.customFontInstalled": "已安装的字体…",
      "s.display.customFontSearch": "搜索已安装的字体",
      "s.display.customFontInstalledHint": "此电脑上安装的字体。每个字体系列只发送一个文件：可变字体包含全部字重，其他字体仅发送常规体。",
      "s.display.customFontVariable": "可变",
      "s.display.customFontTooLarge": "超过 4 MB",
      "s.display.customFontCollection": "字体集合（.ttc），不支持",
      "s.display.customFontNoMatch": "没有匹配的字体。",
      "s.display.customFontDenied": "浏览器未提供已安装的字体。请改为选择字体文件。",
      "s.display.customFontNormal": "常规文本字重",
      "s.display.customFontBold": "粗体文本字重",
      "s.display.customFontWeightsHint": "面板以字体的这些字重绘制常规和粗体文本，中间的字重按比例变化。与其他设置一起保存，仅适用于此字体文件。"
    },
    "catalog": {
      "Custom font": "自定义字体"
    }
  },
  "ja": {
    "strings": {
      "s.display.customFontUpload": "フォントファイルを選択…",
      "s.display.customFontHint": "お手持ちの TTF、OTF または WOFF2 形式のフォントファイル（最大 4 MB）。すぐに保存され、フォントを「カスタムフォント」にしたすべての場所で使われます。可変フォントはすべてのウェイトを備えています。それ以外のフォントでは、太字は 1 つのウェイトから描画されます。",
      "s.display.customFontNone": "フォントファイルがまだありません。元のフォントが使われます。",
      "s.display.customFontSaved": "フォントを保存しました。",
      "s.display.customFontRemoved": "フォントを削除しました。",
      "s.display.customFontInstalled": "インストール済みフォント…",
      "s.display.customFontSearch": "インストール済みフォントを検索",
      "s.display.customFontInstalledHint": "このコンピューターにインストールされているフォントです。ファミリーごとに 1 つのファイルを送信します。可変フォントはすべての太さを含み、それ以外は標準スタイルのみです。",
      "s.display.customFontVariable": "可変",
      "s.display.customFontTooLarge": "4 MB を超えています",
      "s.display.customFontCollection": "フォントコレクション（.ttc）は非対応",
      "s.display.customFontNoMatch": "一致するフォントがありません。",
      "s.display.customFontDenied": "ブラウザーがインストール済みフォントを共有しませんでした。代わりにフォントファイルを選択してください。",
      "s.display.customFontNormal": "標準テキストの太さ",
      "s.display.customFontBold": "太字テキストの太さ",
      "s.display.customFontWeightsHint": "パネルは標準と太字のテキストをフォントのこの太さで描画し、その間の太さは比例して決まります。ほかの設定と一緒に、このフォントファイル用に保存されます。"
    },
    "catalog": {
      "Custom font": "カスタムフォント"
    }
  },
  "ko": {
    "strings": {
      "s.display.customFontUpload": "글꼴 파일 선택…",
      "s.display.customFontHint": "직접 준비한 TTF, OTF 또는 WOFF2 글꼴 파일(최대 4 MB)입니다. 바로 저장되며 글꼴을 ‘사용자 지정 글꼴’로 설정한 모든 곳에서 사용됩니다. 가변 글꼴은 모든 굵기를 포함하며, 그 밖의 글꼴에서는 굵은 글씨가 한 가지 굵기로부터 그려집니다.",
      "s.display.customFontNone": "아직 글꼴 파일이 없습니다. 원래 글꼴이 사용됩니다.",
      "s.display.customFontSaved": "글꼴을 저장했습니다.",
      "s.display.customFontRemoved": "글꼴을 제거했습니다.",
      "s.display.customFontInstalled": "설치된 글꼴…",
      "s.display.customFontSearch": "설치된 글꼴 검색",
      "s.display.customFontInstalledHint": "이 컴퓨터에 설치된 글꼴입니다. 글꼴 모음마다 파일 하나를 보냅니다. 가변 글꼴은 모든 굵기를 포함하고, 그 외에는 보통 스타일만 보냅니다.",
      "s.display.customFontVariable": "가변",
      "s.display.customFontTooLarge": "4MB 초과",
      "s.display.customFontCollection": "글꼴 컬렉션(.ttc), 지원되지 않음",
      "s.display.customFontNoMatch": "일치하는 글꼴이 없습니다.",
      "s.display.customFontDenied": "브라우저가 설치된 글꼴을 공유하지 않았습니다. 대신 글꼴 파일을 선택하세요.",
      "s.display.customFontNormal": "보통 텍스트 굵기",
      "s.display.customFontBold": "굵은 텍스트 굵기",
      "s.display.customFontWeightsHint": "패널은 보통 텍스트와 굵은 텍스트를 글꼴의 이 굵기로 그리며, 그 사이 굵기는 비례해서 정해집니다. 다른 설정과 함께 이 글꼴 파일용으로 저장됩니다."
    },
    "catalog": {
      "Custom font": "사용자 지정 글꼴"
    }
  },
  "id": {
    "strings": {
      "s.display.customFontUpload": "Pilih berkas font…",
      "s.display.customFontHint": "Berkas font milik Anda dalam format TTF, OTF, atau WOFF2 (hingga 4 MB). Berkas langsung disimpan dan dipakai di semua tempat yang memilih font “Font kustom”. Font variabel membawa semua ketebalannya; pada font lain, huruf tebal digambar dari satu ketebalan itu.",
      "s.display.customFontNone": "Belum ada berkas font: font asli yang dipakai.",
      "s.display.customFontSaved": "Font disimpan.",
      "s.display.customFontRemoved": "Font dihapus.",
      "s.display.customFontInstalled": "Font terpasang…",
      "s.display.customFontSearch": "Cari di font terpasang",
      "s.display.customFontInstalledHint": "Font yang terpasang di komputer ini. Satu berkas dikirim per keluarga: font variabel dengan semua ketebalannya, selain itu hanya gaya reguler.",
      "s.display.customFontVariable": "Variabel",
      "s.display.customFontTooLarge": "Lebih dari 4 MB",
      "s.display.customFontCollection": "Koleksi font (.ttc), tidak didukung",
      "s.display.customFontNoMatch": "Tidak ada font yang cocok.",
      "s.display.customFontDenied": "Browser tidak membagikan font yang terpasang. Pilih berkas font saja.",
      "s.display.customFontNormal": "Ketebalan teks normal",
      "s.display.customFontBold": "Ketebalan teks tebal",
      "s.display.customFontWeightsHint": "Panel menggambar teks normal dan tebal dengan ketebalan font ini, dan ketebalan di antaranya secara proporsional. Disimpan bersama pengaturan lain, untuk berkas font ini."
    },
    "catalog": {
      "Custom font": "Font kustom"
    }
  },
  "th": {
    "strings": {
      "s.display.customFontUpload": "เลือกไฟล์ฟอนต์…",
      "s.display.customFontHint": "ไฟล์ฟอนต์ของคุณเองในรูปแบบ TTF, OTF หรือ WOFF2 (ไม่เกิน 4 MB) ไฟล์จะถูกบันทึกทันทีและใช้ในทุกที่ที่เลือกฟอนต์เป็น “ฟอนต์กำหนดเอง” ฟอนต์แบบแปรผันมีน้ำหนักครบทุกแบบ ส่วนฟอนต์อื่นตัวหนาจะวาดจากน้ำหนักเดียว",
      "s.display.customFontNone": "ยังไม่มีไฟล์ฟอนต์: ใช้ฟอนต์เดิม",
      "s.display.customFontSaved": "บันทึกฟอนต์แล้ว",
      "s.display.customFontRemoved": "นำฟอนต์ออกแล้ว",
      "s.display.customFontInstalled": "ฟอนต์ที่ติดตั้งไว้…",
      "s.display.customFontSearch": "ค้นหาในฟอนต์ที่ติดตั้งไว้",
      "s.display.customFontInstalledHint": "ฟอนต์ที่ติดตั้งในคอมพิวเตอร์เครื่องนี้ ระบบจะส่งหนึ่งไฟล์ต่อหนึ่งตระกูล: ฟอนต์แบบปรับได้พร้อมทุกน้ำหนัก ส่วนฟอนต์อื่นส่งเฉพาะแบบปกติ",
      "s.display.customFontVariable": "ปรับได้",
      "s.display.customFontTooLarge": "ใหญ่กว่า 4 MB",
      "s.display.customFontCollection": "ชุดรวมฟอนต์ (.ttc) ไม่รองรับ",
      "s.display.customFontNoMatch": "ไม่พบฟอนต์ที่ตรงกัน",
      "s.display.customFontDenied": "เบราว์เซอร์ไม่ได้แชร์ฟอนต์ที่ติดตั้งไว้ โปรดเลือกไฟล์ฟอนต์แทน",
      "s.display.customFontNormal": "น้ำหนักข้อความปกติ",
      "s.display.customFontBold": "น้ำหนักข้อความตัวหนา",
      "s.display.customFontWeightsHint": "แผงจะวาดข้อความปกติและตัวหนาด้วยน้ำหนักเหล่านี้ของฟอนต์ ส่วนน้ำหนักระหว่างกลางจะเป็นไปตามสัดส่วน บันทึกพร้อมการตั้งค่าอื่น สำหรับไฟล์ฟอนต์นี้"
    },
    "catalog": {
      "Custom font": "ฟอนต์กำหนดเอง"
    }
  },
  "uk": {
    "strings": {
      "s.display.customFontUpload": "Вибрати файл шрифту…",
      "s.display.customFontHint": "Ваш власний файл шрифту у форматі TTF, OTF або WOFF2 (до 4 МБ). Він зберігається одразу й використовується всюди, де вибрано шрифт «Власний шрифт». Варіативний шрифт містить усі свої накреслення; у будь-якого іншого напівжирний малюється з єдиного накреслення.",
      "s.display.customFontNone": "Файлу шрифту ще немає: використовується початковий шрифт.",
      "s.display.customFontSaved": "Шрифт збережено.",
      "s.display.customFontRemoved": "Шрифт вилучено.",
      "s.display.customFontInstalled": "Установлені шрифти…",
      "s.display.customFontSearch": "Пошук серед установлених шрифтів",
      "s.display.customFontInstalledHint": "Шрифти, установлені на цьому комп’ютері. Від кожної родини надсилається один файл: варіативний шрифт з усіма товщинами, інакше лише звичайне накреслення.",
      "s.display.customFontVariable": "Варіативний",
      "s.display.customFontTooLarge": "Більше ніж 4 МБ",
      "s.display.customFontCollection": "Колекція шрифтів (.ttc), не підтримується",
      "s.display.customFontNoMatch": "Немає відповідних шрифтів.",
      "s.display.customFontDenied": "Браузер не надав установлені шрифти. Виберіть натомість файл шрифту.",
      "s.display.customFontNormal": "Товщина звичайного тексту",
      "s.display.customFontBold": "Товщина жирного тексту",
      "s.display.customFontWeightsHint": "Панель малює звичайний і жирний текст цими товщинами шрифту, а проміжні — пропорційно. Зберігається разом з іншими налаштуваннями, для цього файлу шрифту."
    },
    "catalog": {
      "Custom font": "Власний шрифт"
    }
  },
  "hi": {
    "strings": {
      "s.display.customFontUpload": "फ़ॉन्ट फ़ाइल चुनें…",
      "s.display.customFontHint": "आपकी अपनी TTF, OTF या WOFF2 फ़ॉन्ट फ़ाइल (अधिकतम 4 MB)। यह तुरंत सहेजी जाती है और हर उस जगह इस्तेमाल होती है जहाँ फ़ॉन्ट “कस्टम फ़ॉन्ट” चुना गया है। वेरिएबल फ़ॉन्ट में सभी वज़न होते हैं; किसी और फ़ॉन्ट में बोल्ड उसी एक वज़न से बनाया जाता है।",
      "s.display.customFontNone": "अभी कोई फ़ॉन्ट फ़ाइल नहीं है: मूल फ़ॉन्ट इस्तेमाल होता है।",
      "s.display.customFontSaved": "फ़ॉन्ट सहेजा गया।",
      "s.display.customFontRemoved": "फ़ॉन्ट हटाया गया।",
      "s.display.customFontInstalled": "इंस्टॉल किए गए फ़ॉन्ट…",
      "s.display.customFontSearch": "इंस्टॉल किए गए फ़ॉन्ट में खोजें",
      "s.display.customFontInstalledHint": "इस कंप्यूटर पर इंस्टॉल किए गए फ़ॉन्ट। हर परिवार से एक फ़ाइल भेजी जाती है: वेरिएबल फ़ॉन्ट अपने सभी वज़न के साथ, बाकी में केवल सामान्य शैली।",
      "s.display.customFontVariable": "वेरिएबल",
      "s.display.customFontTooLarge": "4 MB से बड़ा",
      "s.display.customFontCollection": "फ़ॉन्ट संग्रह (.ttc), समर्थित नहीं",
      "s.display.customFontNoMatch": "कोई फ़ॉन्ट मेल नहीं खाता।",
      "s.display.customFontDenied": "ब्राउज़र ने इंस्टॉल किए गए फ़ॉन्ट साझा नहीं किए। इसके बजाय कोई फ़ॉन्ट फ़ाइल चुनें।",
      "s.display.customFontNormal": "सामान्य टेक्स्ट का वज़न",
      "s.display.customFontBold": "बोल्ड टेक्स्ट का वज़न",
      "s.display.customFontWeightsHint": "पैनल सामान्य और बोल्ड टेक्स्ट को फ़ॉन्ट के इन वज़न से बनाता है, और बीच के वज़न अनुपात में। अन्य सेटिंग के साथ, इस फ़ॉन्ट फ़ाइल के लिए सहेजा जाता है।"
    },
    "catalog": {
      "Custom font": "कस्टम फ़ॉन्ट"
    }
  },
  "cs": {
    "strings": {
      "s.display.customFontUpload": "Vybrat soubor písma…",
      "s.display.customFontHint": "Váš vlastní soubor písma ve formátu TTF, OTF nebo WOFF2 (do 4 MB). Uloží se hned a použije se všude, kde je jako písmo zvoleno „Vlastní písmo“. Variabilní písmo obsahuje všechny své tloušťky; u ostatních se tučný řez kreslí z jediné tloušťky.",
      "s.display.customFontNone": "Zatím žádný soubor písma: používá se původní písmo.",
      "s.display.customFontSaved": "Písmo uloženo.",
      "s.display.customFontRemoved": "Písmo odebráno.",
      "s.display.customFontInstalled": "Nainstalovaná písma…",
      "s.display.customFontSearch": "Hledat v nainstalovaných písmech",
      "s.display.customFontInstalledHint": "Písma nainstalovaná v tomto počítači. Z každé rodiny se odešle jeden soubor: variabilní písmo se všemi tloušťkami, jinak jen obyčejný řez.",
      "s.display.customFontVariable": "Variabilní",
      "s.display.customFontTooLarge": "Větší než 4 MB",
      "s.display.customFontCollection": "Kolekce písem (.ttc), nepodporováno",
      "s.display.customFontNoMatch": "Žádné písmo neodpovídá.",
      "s.display.customFontDenied": "Prohlížeč nainstalovaná písma nezpřístupnil. Vyberte místo toho soubor písma.",
      "s.display.customFontNormal": "Tloušťka běžného textu",
      "s.display.customFontBold": "Tloušťka tučného textu",
      "s.display.customFontWeightsHint": "Panel kreslí běžný a tučný text těmito tloušťkami písma a tloušťky mezi nimi poměrně. Ukládá se s ostatním nastavením, pro tento soubor písma."
    },
    "catalog": {
      "Custom font": "Vlastní písmo"
    }
  },
  "ar": {
    "strings": {
      "s.display.customFontUpload": "اختيار ملف خط…",
      "s.display.customFontHint": "ملف خط خاص بك بصيغة TTF أو OTF أو WOFF2 (حتى 4 ميغابايت). يُحفظ فورًا ويُستخدم في كل موضع يكون الخط المختار فيه «خط مخصص». الخط المتغير يتضمن جميع أوزانه؛ أما مع أي خط آخر فيُرسم الخط العريض من الوزن الوحيد.",
      "s.display.customFontNone": "لا يوجد ملف خط بعد: يُستخدم الخط الأصلي.",
      "s.display.customFontSaved": "تم حفظ الخط.",
      "s.display.customFontRemoved": "تمت إزالة الخط.",
      "s.display.customFontInstalled": "الخطوط المثبّتة…",
      "s.display.customFontSearch": "ابحث في الخطوط المثبّتة",
      "s.display.customFontInstalledHint": "الخطوط المثبّتة على هذا الحاسوب. يُرسل ملف واحد لكل عائلة: الخط المتغيّر بكل أوزانه، وفي غيره النمط العادي فقط.",
      "s.display.customFontVariable": "متغيّر",
      "s.display.customFontTooLarge": "أكبر من 4 م.ب",
      "s.display.customFontCollection": "مجموعة خطوط (.ttc)، غير مدعومة",
      "s.display.customFontNoMatch": "لا يوجد خط مطابق.",
      "s.display.customFontDenied": "لم يشارك المتصفح الخطوط المثبّتة. اختر ملف خط بدلًا من ذلك.",
      "s.display.customFontNormal": "وزن النص العادي",
      "s.display.customFontBold": "وزن النص العريض",
      "s.display.customFontWeightsHint": "ترسم اللوحة النص العادي والعريض بهذين الوزنين من الخط، والأوزان التي بينهما بالتناسب. يُحفظ مع الإعدادات الأخرى، لملف الخط هذا."
    },
    "catalog": {
      "Custom font": "خط مخصص"
    }
  },
  "zh-Hant": {
    "strings": {
      "s.display.customFontUpload": "選擇字型檔案…",
      "s.display.customFontHint": "您自己的 TTF、OTF 或 WOFF2 字型檔案（最大 4 MB）。檔案會立即儲存，並用於所有將字型設為「自訂字型」的位置。可變字型內含所有字重；其他字型的粗體則由單一字重繪製而成。",
      "s.display.customFontNone": "尚無字型檔案：使用原始字型。",
      "s.display.customFontSaved": "字型已儲存。",
      "s.display.customFontRemoved": "字型已移除。",
      "s.display.customFontInstalled": "已安裝的字型…",
      "s.display.customFontSearch": "搜尋已安裝的字型",
      "s.display.customFontInstalledHint": "這部電腦上安裝的字型。每個字型家族只傳送一個檔案：可變字型包含所有字重，其他字型僅傳送標準體。",
      "s.display.customFontVariable": "可變",
      "s.display.customFontTooLarge": "超過 4 MB",
      "s.display.customFontCollection": "字型集合（.ttc），不支援",
      "s.display.customFontNoMatch": "沒有相符的字型。",
      "s.display.customFontDenied": "瀏覽器未提供已安裝的字型。請改為選擇字型檔案。",
      "s.display.customFontNormal": "一般文字字重",
      "s.display.customFontBold": "粗體文字字重",
      "s.display.customFontWeightsHint": "面板以字型的這些字重繪製一般與粗體文字，中間的字重按比例變化。與其他設定一起儲存，僅適用於此字型檔案。"
    },
    "catalog": {
      "Custom font": "自訂字型"
    }
  },
  "fa": {
    "strings": {
      "s.display.customFontUpload": "انتخاب فایل فونت…",
      "s.display.customFontHint": "فایل فونت TTF، OTF یا WOFF2 خودتان (حداکثر ۴ مگابایت). بلافاصله ذخیره می‌شود و در هر جا که فونت روی «فونت سفارشی» باشد استفاده می‌گردد. فونت متغیر همه وزن‌هایش را می‌آورد؛ در غیر این صورت ضخیم از همان یک وزن ترسیم می‌شود.",
      "s.display.customFontNone": "هنوز فایل فونتی نیست: فونت اصلی استفاده می‌شود.",
      "s.display.customFontSaved": "فونت ذخیره شد.",
      "s.display.customFontRemoved": "فونت حذف شد.",
      "s.display.customFontInstalled": "فونت‌های نصب‌شده…",
      "s.display.customFontSearch": "جستجو در فونت‌های نصب‌شده",
      "s.display.customFontInstalledHint": "فونت‌های نصب‌شده روی این رایانه. از هر خانواده یک فایل ارسال می‌شود: فونت متغیر با همه وزن‌هایش، وگرنه فقط سبک معمولی.",
      "s.display.customFontVariable": "متغیر",
      "s.display.customFontTooLarge": "بزرگ‌تر از ۴ مگابایت",
      "s.display.customFontCollection": "مجموعه فونت (.ttc)، پشتیبانی نمی‌شود",
      "s.display.customFontNoMatch": "هیچ فونتی مطابقت ندارد.",
      "s.display.customFontDenied": "مرورگر فونت‌های نصب‌شده را به اشتراک نگذاشت. به جای آن یک فایل فونت انتخاب کنید."
    },
    "catalog": {
      "Custom font": "فونت سفارشی"
    }
  }
}));
