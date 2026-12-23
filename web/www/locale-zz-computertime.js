'use strict';
// PhoneBox interface translations for the Computer time widget and its settings. See docs/DEVELOPMENT.md for the locale checks.
// Loads after locale-zz-night.js and uses its deep merge (check-release.py parses the literal below).
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "en": {
    "strings": {
      "s.computerTime.title": "Computer time",
      "s.computerTime.enable": "Record how long each app is in front (for the Computer time widget)",
      "s.computerTime.hint": "Only app names and the time per day are kept, on this computer, for 30 days: no window titles, addresses or documents. Time counts while the computer is in use, not while it is idle, locked or asleep. The phone gets only the totals and the top apps its widget shows. Turning this off stops the recording; Clear deletes what was recorded.",
      "s.computerTime.idle": "Stop counting after (minutes without the keyboard or the mouse)",
      "s.computerTime.ignore": "Apps to ignore, one per line",
      "s.computerTime.ignoreHint": "An ignored app is not recorded at all, and what was recorded of it is deleted when you save. Click a recorded app to ignore it:",
      "s.computerTime.ignoreApp": "Ignore {app}",
      "s.computerTime.none": "Nothing recorded yet",
      "s.computerTime.clear": "Clear recorded times",
      "s.computerTime.clearConfirm": "Delete all recorded app times?",
      "s.computerTime.cleared": "Recorded times deleted",
      "w.computerTime.title": "Computer time",
      "w.computerTime.today": "Today",
      "w.computerTime.week": "7 days",
      "w.computerTime.turnOn": "Turn on Computer time in Settings › General on the computer",
      "w.computerTime.windowsOnly": "Computer time needs a Windows computer",
      "w.computerTime.nothing": "Nothing recorded yet",
      "w.computerTime.notHere": "Save the settings first, or update PhoneBox on the computer"
    }
  },
  "tr": {
    "strings": {
      "s.computerTime.title": "Bilgisayar süresi",
      "s.computerTime.enable": "Her uygulamanın ne kadar süre önde olduğunu kaydet (Bilgisayar süresi widget'ı için)",
      "s.computerTime.hint": "Yalnızca uygulama adları ve günlük süreler bu bilgisayarda 30 gün tutulur: pencere başlıkları, adresler veya belgeler tutulmaz. Süre bilgisayar kullanılırken sayılır; boşta, kilitli veya uykudayken sayılmaz. Telefon yalnızca widget'ın gösterdiği toplamları ve en çok kullanılan uygulamaları alır. Bunu kapatmak kaydı durdurur; Temizle kaydedilenleri siler.",
      "s.computerTime.idle": "Saymayı durdurma süresi (klavye veya fare kullanılmadan geçen dakika)",
      "s.computerTime.ignore": "Yok sayılacak uygulamalar, her satıra bir tane",
      "s.computerTime.ignoreHint": "Yok sayılan uygulama hiç kaydedilmez ve ayarları kaydettiğinizde önceki süreleri silinir. Yok saymak için kayıtlı bir uygulamaya tıklayın:",
      "s.computerTime.ignoreApp": "{app} uygulamasını yok say",
      "s.computerTime.none": "Henüz kayıt yok",
      "s.computerTime.clear": "Kayıtlı süreleri temizle",
      "s.computerTime.clearConfirm": "Kayıtlı tüm uygulama süreleri silinsin mi?",
      "s.computerTime.cleared": "Kayıtlı süreler silindi",
      "w.computerTime.title": "Bilgisayar süresi",
      "w.computerTime.today": "Bugün",
      "w.computerTime.week": "7 gün",
      "w.computerTime.turnOn": "Bilgisayarda Ayarlar › Genel'den Bilgisayar süresini açın",
      "w.computerTime.windowsOnly": "Bilgisayar süresi için Windows bilgisayar gerekir",
      "w.computerTime.nothing": "Henüz kayıt yok",
      "w.computerTime.notHere": "Önce ayarları kaydedin veya bilgisayardaki PhoneBox'ı güncelleyin"
    },
    "catalog": {
      "Computer time": "Bilgisayar süresi",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Bilgisayarda her uygulamayı ne kadar kullandığınız: bugünün toplamı, en çok kullanılan uygulamalar ve son 7 gün. Ayarlar › Genel › Bilgisayar süresi bölümünde açana kadar kapalıdır. Yalnızca Windows.",
      "Start with": "Başlangıç görünümü",
      "Today": "Bugün",
      "Last 7 days": "Son 7 gün",
      "Apps shown": "Gösterilen uygulama sayısı",
      "Show the 7-day chart": "7 günlük grafiği göster"
    }
  },
  "de": {
    "strings": {
      "s.computerTime.title": "Computerzeit",
      "s.computerTime.enable": "Aufzeichnen, wie lange jede App im Vordergrund ist (für das Widget Computerzeit)",
      "s.computerTime.hint": "Gespeichert werden nur App-Namen und die Zeit pro Tag, auf diesem Computer, 30 Tage lang: keine Fenstertitel, Adressen oder Dokumente. Die Zeit zählt, solange der Computer benutzt wird, nicht im Leerlauf, gesperrt oder im Ruhezustand. Das Telefon bekommt nur die Summen und die meistgenutzten Apps, die sein Widget zeigt. Ausschalten stoppt die Aufzeichnung; Löschen entfernt das Aufgezeichnete.",
      "s.computerTime.idle": "Nicht mehr zählen nach (Minuten ohne Tastatur oder Maus)",
      "s.computerTime.ignore": "Zu ignorierende Apps, eine pro Zeile",
      "s.computerTime.ignoreHint": "Eine ignorierte App wird gar nicht aufgezeichnet, und ihre bisherigen Zeiten werden beim Speichern gelöscht. Klicke auf eine aufgezeichnete App, um sie zu ignorieren:",
      "s.computerTime.ignoreApp": "{app} ignorieren",
      "s.computerTime.none": "Noch nichts aufgezeichnet",
      "s.computerTime.clear": "Aufgezeichnete Zeiten löschen",
      "s.computerTime.clearConfirm": "Alle aufgezeichneten App-Zeiten löschen?",
      "s.computerTime.cleared": "Aufgezeichnete Zeiten gelöscht",
      "w.computerTime.title": "Computerzeit",
      "w.computerTime.today": "Heute",
      "w.computerTime.week": "7 Tage",
      "w.computerTime.turnOn": "Schalte Computerzeit am Computer unter Einstellungen › Allgemein ein",
      "w.computerTime.windowsOnly": "Computerzeit braucht einen Windows-Computer",
      "w.computerTime.nothing": "Noch nichts aufgezeichnet",
      "w.computerTime.notHere": "Speichere zuerst die Einstellungen oder aktualisiere PhoneBox auf dem Computer"
    },
    "catalog": {
      "Computer time": "Computerzeit",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Wie lange du jede App am Computer genutzt hast: die Summe von heute, die meistgenutzten Apps und die letzten 7 Tage. Aus, bis du es unter Einstellungen › Allgemein › Computerzeit einschaltest. Nur Windows.",
      "Start with": "Beginnen mit",
      "Today": "Heute",
      "Last 7 days": "Letzte 7 Tage",
      "Apps shown": "Angezeigte Apps",
      "Show the 7-day chart": "7-Tage-Diagramm anzeigen"
    }
  },
  "fr": {
    "strings": {
      "s.computerTime.title": "Temps d’ordinateur",
      "s.computerTime.enable": "Enregistrer combien de temps chaque application est au premier plan (pour le widget Temps d’ordinateur)",
      "s.computerTime.hint": "Seuls les noms des applications et le temps par jour sont conservés, sur cet ordinateur, pendant 30 jours : ni titres de fenêtres, ni adresses, ni documents. Le temps compte quand l’ordinateur est utilisé, pas quand il est inactif, verrouillé ou en veille. Le téléphone ne reçoit que les totaux et les applications principales que montre son widget. Désactiver arrête l’enregistrement ; Effacer supprime ce qui a été enregistré.",
      "s.computerTime.idle": "Arrêter de compter après (minutes sans clavier ni souris)",
      "s.computerTime.ignore": "Applications à ignorer, une par ligne",
      "s.computerTime.ignoreHint": "Une application ignorée n’est pas du tout enregistrée, et ses temps déjà enregistrés sont supprimés quand vous sauvegardez les paramètres. Cliquez sur une application enregistrée pour l’ignorer :",
      "s.computerTime.ignoreApp": "Ignorer {app}",
      "s.computerTime.none": "Rien d’enregistré pour l’instant",
      "s.computerTime.clear": "Effacer les temps enregistrés",
      "s.computerTime.clearConfirm": "Supprimer tous les temps d’application enregistrés ?",
      "s.computerTime.cleared": "Temps enregistrés supprimés",
      "w.computerTime.title": "Temps d’ordinateur",
      "w.computerTime.today": "Aujourd’hui",
      "w.computerTime.week": "7 jours",
      "w.computerTime.turnOn": "Activez Temps d’ordinateur dans Paramètres › Général sur l’ordinateur",
      "w.computerTime.windowsOnly": "Temps d’ordinateur nécessite un ordinateur Windows",
      "w.computerTime.nothing": "Rien d’enregistré pour l’instant",
      "w.computerTime.notHere": "Enregistrez d’abord les paramètres, ou mettez à jour PhoneBox sur l’ordinateur"
    },
    "catalog": {
      "Computer time": "Temps d’ordinateur",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Combien de temps vous avez utilisé chaque application sur l’ordinateur : le total du jour, les applications principales et les 7 derniers jours. Désactivé jusqu’à ce que vous l’activiez dans Paramètres › Général › Temps d’ordinateur. Windows uniquement.",
      "Start with": "Commencer par",
      "Today": "Aujourd’hui",
      "Last 7 days": "7 derniers jours",
      "Apps shown": "Applications affichées",
      "Show the 7-day chart": "Afficher le graphique des 7 jours"
    }
  },
  "es": {
    "strings": {
      "s.computerTime.title": "Tiempo de ordenador",
      "s.computerTime.enable": "Registrar cuánto tiempo está cada aplicación en primer plano (para el widget Tiempo de ordenador)",
      "s.computerTime.hint": "Solo se guardan los nombres de las aplicaciones y el tiempo por día, en este ordenador, durante 30 días: ni títulos de ventanas, ni direcciones, ni documentos. El tiempo cuenta mientras se usa el ordenador, no mientras está inactivo, bloqueado o suspendido. El teléfono recibe solo los totales y las aplicaciones principales que muestra su widget. Al desactivarlo se detiene el registro; Borrar elimina lo registrado.",
      "s.computerTime.idle": "Dejar de contar después de (minutos sin teclado ni ratón)",
      "s.computerTime.ignore": "Aplicaciones que ignorar, una por línea",
      "s.computerTime.ignoreHint": "Una aplicación ignorada no se registra en absoluto, y lo registrado de ella se elimina al guardar. Haz clic en una aplicación registrada para ignorarla:",
      "s.computerTime.ignoreApp": "Ignorar {app}",
      "s.computerTime.none": "Aún no hay nada registrado",
      "s.computerTime.clear": "Borrar los tiempos registrados",
      "s.computerTime.clearConfirm": "¿Eliminar todos los tiempos de aplicaciones registrados?",
      "s.computerTime.cleared": "Tiempos registrados eliminados",
      "w.computerTime.title": "Tiempo de ordenador",
      "w.computerTime.today": "Hoy",
      "w.computerTime.week": "7 días",
      "w.computerTime.turnOn": "Activa Tiempo de ordenador en Ajustes › General en el ordenador",
      "w.computerTime.windowsOnly": "Tiempo de ordenador necesita un ordenador con Windows",
      "w.computerTime.nothing": "Aún no hay nada registrado",
      "w.computerTime.notHere": "Guarda primero los ajustes o actualiza PhoneBox en el ordenador"
    },
    "catalog": {
      "Computer time": "Tiempo de ordenador",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Cuánto tiempo has usado cada aplicación en el ordenador: el total de hoy, las aplicaciones principales y los últimos 7 días. Desactivado hasta que lo actives en Ajustes › General › Tiempo de ordenador. Solo Windows.",
      "Start with": "Empezar con",
      "Today": "Hoy",
      "Last 7 days": "Últimos 7 días",
      "Apps shown": "Aplicaciones mostradas",
      "Show the 7-day chart": "Mostrar el gráfico de 7 días"
    }
  },
  "it": {
    "strings": {
      "s.computerTime.title": "Tempo al computer",
      "s.computerTime.enable": "Registra per quanto tempo ogni app è in primo piano (per il widget Tempo al computer)",
      "s.computerTime.hint": "Vengono conservati solo i nomi delle app e il tempo al giorno, su questo computer, per 30 giorni: niente titoli delle finestre, indirizzi o documenti. Il tempo conta mentre il computer è in uso, non quando è inattivo, bloccato o in sospensione. Il telefono riceve solo i totali e le app principali che il suo widget mostra. Disattivandolo la registrazione si ferma; Cancella elimina quanto registrato.",
      "s.computerTime.idle": "Smetti di contare dopo (minuti senza tastiera né mouse)",
      "s.computerTime.ignore": "App da ignorare, una per riga",
      "s.computerTime.ignoreHint": "Un'app ignorata non viene registrata affatto, e quanto registrato finora viene eliminato quando salvi. Fai clic su un'app registrata per ignorarla:",
      "s.computerTime.ignoreApp": "Ignora {app}",
      "s.computerTime.none": "Ancora nulla di registrato",
      "s.computerTime.clear": "Cancella i tempi registrati",
      "s.computerTime.clearConfirm": "Eliminare tutti i tempi delle app registrati?",
      "s.computerTime.cleared": "Tempi registrati eliminati",
      "w.computerTime.title": "Tempo al computer",
      "w.computerTime.today": "Oggi",
      "w.computerTime.week": "7 giorni",
      "w.computerTime.turnOn": "Attiva Tempo al computer in Impostazioni › Generali sul computer",
      "w.computerTime.windowsOnly": "Tempo al computer richiede un computer Windows",
      "w.computerTime.nothing": "Ancora nulla di registrato",
      "w.computerTime.notHere": "Salva prima le impostazioni, o aggiorna PhoneBox sul computer"
    },
    "catalog": {
      "Computer time": "Tempo al computer",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Per quanto tempo hai usato ogni app sul computer: il totale di oggi, le app principali e gli ultimi 7 giorni. Disattivato finché non lo attivi in Impostazioni › Generali › Tempo al computer. Solo Windows.",
      "Start with": "Inizia con",
      "Today": "Oggi",
      "Last 7 days": "Ultimi 7 giorni",
      "Apps shown": "App mostrate",
      "Show the 7-day chart": "Mostra il grafico dei 7 giorni"
    }
  },
  "pt": {
    "strings": {
      "s.computerTime.title": "Tempo de computador",
      "s.computerTime.enable": "Registar quanto tempo cada aplicação está em primeiro plano (para o widget Tempo de computador)",
      "s.computerTime.hint": "Só são guardados os nomes das aplicações e o tempo por dia, neste computador, durante 30 dias: sem títulos de janelas, endereços ou documentos. O tempo conta enquanto o computador está a ser usado, não quando está inativo, bloqueado ou suspenso. O telemóvel recebe apenas os totais e as aplicações principais que o seu widget mostra. Desligar para o registo; Limpar elimina o que foi registado.",
      "s.computerTime.idle": "Parar de contar após (minutos sem teclado nem rato)",
      "s.computerTime.ignore": "Aplicações a ignorar, uma por linha",
      "s.computerTime.ignoreHint": "Uma aplicação ignorada não é registada de todo, e o que foi registado dela é eliminado ao guardar. Clique numa aplicação registada para a ignorar:",
      "s.computerTime.ignoreApp": "Ignorar {app}",
      "s.computerTime.none": "Ainda nada registado",
      "s.computerTime.clear": "Limpar os tempos registados",
      "s.computerTime.clearConfirm": "Eliminar todos os tempos de aplicações registados?",
      "s.computerTime.cleared": "Tempos registados eliminados",
      "w.computerTime.title": "Tempo de computador",
      "w.computerTime.today": "Hoje",
      "w.computerTime.week": "7 dias",
      "w.computerTime.turnOn": "Ative Tempo de computador em Definições › Geral no computador",
      "w.computerTime.windowsOnly": "Tempo de computador precisa de um computador Windows",
      "w.computerTime.nothing": "Ainda nada registado",
      "w.computerTime.notHere": "Guarde primeiro as definições ou atualize o PhoneBox no computador"
    },
    "catalog": {
      "Computer time": "Tempo de computador",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Quanto tempo usou cada aplicação no computador: o total de hoje, as aplicações principais e os últimos 7 dias. Desligado até o ativar em Definições › Geral › Tempo de computador. Apenas Windows.",
      "Start with": "Começar com",
      "Today": "Hoje",
      "Last 7 days": "Últimos 7 dias",
      "Apps shown": "Aplicações mostradas",
      "Show the 7-day chart": "Mostrar o gráfico de 7 dias"
    }
  },
  "pt-BR": {
    "strings": {
      "s.computerTime.title": "Tempo de computador",
      "s.computerTime.enable": "Registrar quanto tempo cada aplicativo fica em primeiro plano (para o widget Tempo de computador)",
      "s.computerTime.hint": "Só são guardados os nomes dos aplicativos e o tempo por dia, neste computador, por 30 dias: sem títulos de janelas, endereços ou documentos. O tempo conta enquanto o computador está em uso, não quando está ocioso, bloqueado ou suspenso. O celular recebe apenas os totais e os principais aplicativos que seu widget mostra. Desativar interrompe o registro; Limpar exclui o que foi registrado.",
      "s.computerTime.idle": "Parar de contar após (minutos sem teclado nem mouse)",
      "s.computerTime.ignore": "Aplicativos a ignorar, um por linha",
      "s.computerTime.ignoreHint": "Um aplicativo ignorado não é registrado de forma alguma, e o que foi registrado dele é excluído ao salvar. Clique em um aplicativo registrado para ignorá-lo:",
      "s.computerTime.ignoreApp": "Ignorar {app}",
      "s.computerTime.none": "Nada registrado ainda",
      "s.computerTime.clear": "Limpar os tempos registrados",
      "s.computerTime.clearConfirm": "Excluir todos os tempos de aplicativos registrados?",
      "s.computerTime.cleared": "Tempos registrados excluídos",
      "w.computerTime.title": "Tempo de computador",
      "w.computerTime.today": "Hoje",
      "w.computerTime.week": "7 dias",
      "w.computerTime.turnOn": "Ative Tempo de computador em Configurações › Geral no computador",
      "w.computerTime.windowsOnly": "Tempo de computador precisa de um computador Windows",
      "w.computerTime.nothing": "Nada registrado ainda",
      "w.computerTime.notHere": "Salve primeiro as configurações ou atualize o PhoneBox no computador"
    },
    "catalog": {
      "Computer time": "Tempo de computador",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Quanto tempo você usou cada aplicativo no computador: o total de hoje, os principais aplicativos e os últimos 7 dias. Desativado até você ativar em Configurações › Geral › Tempo de computador. Somente Windows.",
      "Start with": "Começar com",
      "Today": "Hoje",
      "Last 7 days": "Últimos 7 dias",
      "Apps shown": "Aplicativos exibidos",
      "Show the 7-day chart": "Mostrar o gráfico de 7 dias"
    }
  },
  "ro": {
    "strings": {
      "s.computerTime.title": "Timp la computer",
      "s.computerTime.enable": "Înregistrează cât timp este fiecare aplicație în prim-plan (pentru widgetul Timp la computer)",
      "s.computerTime.hint": "Se păstrează doar numele aplicațiilor și timpul pe zi, pe acest computer, timp de 30 de zile: fără titluri de ferestre, adrese sau documente. Timpul se numără cât computerul este folosit, nu când este inactiv, blocat sau în repaus. Telefonul primește doar totalurile și aplicațiile principale pe care le arată widgetul său. Dezactivarea oprește înregistrarea; Șterge elimină ce s-a înregistrat.",
      "s.computerTime.idle": "Oprește numărarea după (minute fără tastatură sau mouse)",
      "s.computerTime.ignore": "Aplicații de ignorat, câte una pe rând",
      "s.computerTime.ignoreHint": "O aplicație ignorată nu se înregistrează deloc, iar ce s-a înregistrat despre ea se șterge când salvați. Dați clic pe o aplicație înregistrată ca să o ignorați:",
      "s.computerTime.ignoreApp": "Ignoră {app}",
      "s.computerTime.none": "Încă nimic înregistrat",
      "s.computerTime.clear": "Șterge timpii înregistrați",
      "s.computerTime.clearConfirm": "Ștergeți toți timpii de aplicații înregistrați?",
      "s.computerTime.cleared": "Timpii înregistrați au fost șterși",
      "w.computerTime.title": "Timp la computer",
      "w.computerTime.today": "Azi",
      "w.computerTime.week": "7 zile",
      "w.computerTime.turnOn": "Activați Timp la computer în Setări › General pe computer",
      "w.computerTime.windowsOnly": "Timp la computer are nevoie de un computer cu Windows",
      "w.computerTime.nothing": "Încă nimic înregistrat",
      "w.computerTime.notHere": "Salvați mai întâi setările sau actualizați PhoneBox pe computer"
    },
    "catalog": {
      "Computer time": "Timp la computer",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Cât timp ați folosit fiecare aplicație pe computer: totalul de azi, aplicațiile principale și ultimele 7 zile. Dezactivat până îl activați în Setări › General › Timp la computer. Numai Windows.",
      "Start with": "Începe cu",
      "Today": "Azi",
      "Last 7 days": "Ultimele 7 zile",
      "Apps shown": "Aplicații afișate",
      "Show the 7-day chart": "Afișează graficul pe 7 zile"
    }
  },
  "nl": {
    "strings": {
      "s.computerTime.title": "Computertijd",
      "s.computerTime.enable": "Vastleggen hoelang elke app op de voorgrond staat (voor de widget Computertijd)",
      "s.computerTime.hint": "Alleen app-namen en de tijd per dag worden bewaard, op deze computer, 30 dagen lang: geen venstertitels, adressen of documenten. Tijd telt zolang de computer wordt gebruikt, niet als die inactief, vergrendeld of in slaapstand is. De telefoon krijgt alleen de totalen en de meestgebruikte apps die zijn widget toont. Uitzetten stopt het vastleggen; Wissen verwijdert wat is vastgelegd.",
      "s.computerTime.idle": "Stoppen met tellen na (minuten zonder toetsenbord of muis)",
      "s.computerTime.ignore": "Apps om te negeren, één per regel",
      "s.computerTime.ignoreHint": "Een genegeerde app wordt helemaal niet vastgelegd, en wat ervan is vastgelegd wordt bij het opslaan verwijderd. Klik op een vastgelegde app om die te negeren:",
      "s.computerTime.ignoreApp": "{app} negeren",
      "s.computerTime.none": "Nog niets vastgelegd",
      "s.computerTime.clear": "Vastgelegde tijden wissen",
      "s.computerTime.clearConfirm": "Alle vastgelegde app-tijden verwijderen?",
      "s.computerTime.cleared": "Vastgelegde tijden verwijderd",
      "w.computerTime.title": "Computertijd",
      "w.computerTime.today": "Vandaag",
      "w.computerTime.week": "7 dagen",
      "w.computerTime.turnOn": "Zet Computertijd aan in Instellingen › Algemeen op de computer",
      "w.computerTime.windowsOnly": "Computertijd heeft een Windows-computer nodig",
      "w.computerTime.nothing": "Nog niets vastgelegd",
      "w.computerTime.notHere": "Sla eerst de instellingen op, of werk PhoneBox op de computer bij"
    },
    "catalog": {
      "Computer time": "Computertijd",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Hoelang je elke app op de computer hebt gebruikt: het totaal van vandaag, de meestgebruikte apps en de laatste 7 dagen. Uit totdat je het aanzet in Instellingen › Algemeen › Computertijd. Alleen Windows.",
      "Start with": "Beginnen met",
      "Today": "Vandaag",
      "Last 7 days": "Laatste 7 dagen",
      "Apps shown": "Getoonde apps",
      "Show the 7-day chart": "De 7-dagengrafiek tonen"
    }
  },
  "pl": {
    "strings": {
      "s.computerTime.title": "Czas przy komputerze",
      "s.computerTime.enable": "Zapisuj, jak długo każda aplikacja jest na pierwszym planie (dla widżetu Czas przy komputerze)",
      "s.computerTime.hint": "Zapisywane są tylko nazwy aplikacji i czas na dzień, na tym komputerze, przez 30 dni: bez tytułów okien, adresów i dokumentów. Czas liczy się, gdy komputer jest używany, a nie gdy jest bezczynny, zablokowany lub uśpiony. Telefon dostaje tylko sumy i najczęściej używane aplikacje, które pokazuje jego widżet. Wyłączenie zatrzymuje zapis; Wyczyść usuwa to, co zapisano.",
      "s.computerTime.idle": "Przestań liczyć po (minuty bez klawiatury i myszy)",
      "s.computerTime.ignore": "Ignorowane aplikacje, po jednej w wierszu",
      "s.computerTime.ignoreHint": "Ignorowana aplikacja nie jest w ogóle zapisywana, a jej dotychczasowe czasy są usuwane przy zapisie ustawień. Kliknij zapisaną aplikację, aby ją ignorować:",
      "s.computerTime.ignoreApp": "Ignoruj: {app}",
      "s.computerTime.none": "Nic jeszcze nie zapisano",
      "s.computerTime.clear": "Wyczyść zapisane czasy",
      "s.computerTime.clearConfirm": "Usunąć wszystkie zapisane czasy aplikacji?",
      "s.computerTime.cleared": "Zapisane czasy usunięte",
      "w.computerTime.title": "Czas przy komputerze",
      "w.computerTime.today": "Dzisiaj",
      "w.computerTime.week": "7 dni",
      "w.computerTime.turnOn": "Włącz Czas przy komputerze w Ustawienia › Ogólne na komputerze",
      "w.computerTime.windowsOnly": "Czas przy komputerze wymaga komputera z Windows",
      "w.computerTime.nothing": "Nic jeszcze nie zapisano",
      "w.computerTime.notHere": "Najpierw zapisz ustawienia albo zaktualizuj PhoneBox na komputerze"
    },
    "catalog": {
      "Computer time": "Czas przy komputerze",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Jak długo używasz każdej aplikacji na komputerze: dzisiejsza suma, najczęściej używane aplikacje i ostatnie 7 dni. Wyłączone, dopóki nie włączysz tego w Ustawienia › Ogólne › Czas przy komputerze. Tylko Windows.",
      "Start with": "Zacznij od",
      "Today": "Dzisiaj",
      "Last 7 days": "Ostatnie 7 dni",
      "Apps shown": "Liczba aplikacji",
      "Show the 7-day chart": "Pokaż wykres z 7 dni"
    }
  },
  "ru": {
    "strings": {
      "s.computerTime.title": "Время за компьютером",
      "s.computerTime.enable": "Записывать, сколько времени каждое приложение на переднем плане (для виджета «Время за компьютером»)",
      "s.computerTime.hint": "Хранятся только названия приложений и время за день, на этом компьютере, 30 дней: без заголовков окон, адресов и документов. Время считается, пока компьютером пользуются, а не когда он бездействует, заблокирован или спит. Телефон получает только итоги и главные приложения, которые показывает его виджет. Выключение останавливает запись; «Очистить» удаляет записанное.",
      "s.computerTime.idle": "Прекращать отсчёт через (минут без клавиатуры и мыши)",
      "s.computerTime.ignore": "Игнорируемые приложения, по одному в строке",
      "s.computerTime.ignoreHint": "Игнорируемое приложение не записывается совсем, а уже записанное о нём удаляется при сохранении. Нажмите на записанное приложение, чтобы игнорировать его:",
      "s.computerTime.ignoreApp": "Игнорировать {app}",
      "s.computerTime.none": "Пока ничего не записано",
      "s.computerTime.clear": "Очистить записанное время",
      "s.computerTime.clearConfirm": "Удалить всё записанное время приложений?",
      "s.computerTime.cleared": "Записанное время удалено",
      "w.computerTime.title": "Время за компьютером",
      "w.computerTime.today": "Сегодня",
      "w.computerTime.week": "7 дней",
      "w.computerTime.turnOn": "Включите «Время за компьютером» в разделе Настройки › Общие на компьютере",
      "w.computerTime.windowsOnly": "Для «Времени за компьютером» нужен компьютер с Windows",
      "w.computerTime.nothing": "Пока ничего не записано",
      "w.computerTime.notHere": "Сначала сохраните настройки или обновите PhoneBox на компьютере"
    },
    "catalog": {
      "Computer time": "Время за компьютером",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Сколько времени вы пользовались каждым приложением на компьютере: итог за сегодня, главные приложения и последние 7 дней. Выключено, пока вы не включите это в разделе Настройки › Общие › Время за компьютером. Только Windows.",
      "Start with": "Начинать с",
      "Today": "Сегодня",
      "Last 7 days": "Последние 7 дней",
      "Apps shown": "Сколько приложений показывать",
      "Show the 7-day chart": "Показывать график за 7 дней"
    }
  },
  "el": {
    "strings": {
      "s.computerTime.title": "Χρόνος στον υπολογιστή",
      "s.computerTime.enable": "Καταγραφή του χρόνου που κάθε εφαρμογή είναι σε πρώτο πλάνο (για το widget Χρόνος στον υπολογιστή)",
      "s.computerTime.hint": "Κρατούνται μόνο τα ονόματα των εφαρμογών και ο χρόνος ανά ημέρα, σε αυτόν τον υπολογιστή, για 30 ημέρες: όχι τίτλοι παραθύρων, διευθύνσεις ή έγγραφα. Ο χρόνος μετράει όσο ο υπολογιστής χρησιμοποιείται, όχι όταν είναι αδρανής, κλειδωμένος ή σε αναστολή. Το τηλέφωνο λαμβάνει μόνο τα σύνολα και τις κύριες εφαρμογές που δείχνει το widget του. Η απενεργοποίηση σταματά την καταγραφή· η Εκκαθάριση διαγράφει όσα καταγράφηκαν.",
      "s.computerTime.idle": "Διακοπή μέτρησης μετά από (λεπτά χωρίς πληκτρολόγιο ή ποντίκι)",
      "s.computerTime.ignore": "Εφαρμογές προς παράβλεψη, μία ανά γραμμή",
      "s.computerTime.ignoreHint": "Μια εφαρμογή που παραβλέπεται δεν καταγράφεται καθόλου, και όσα καταγράφηκαν γι’ αυτήν διαγράφονται όταν αποθηκεύετε. Κάντε κλικ σε μια καταγεγραμμένη εφαρμογή για να την παραβλέψετε:",
      "s.computerTime.ignoreApp": "Παράβλεψη: {app}",
      "s.computerTime.none": "Δεν έχει καταγραφεί τίποτα ακόμη",
      "s.computerTime.clear": "Εκκαθάριση καταγεγραμμένων χρόνων",
      "s.computerTime.clearConfirm": "Διαγραφή όλων των καταγεγραμμένων χρόνων εφαρμογών;",
      "s.computerTime.cleared": "Οι καταγεγραμμένοι χρόνοι διαγράφηκαν",
      "w.computerTime.title": "Χρόνος στον υπολογιστή",
      "w.computerTime.today": "Σήμερα",
      "w.computerTime.week": "7 ημέρες",
      "w.computerTime.turnOn": "Ενεργοποιήστε τον Χρόνο στον υπολογιστή στις Ρυθμίσεις › Γενικά στον υπολογιστή",
      "w.computerTime.windowsOnly": "Ο Χρόνος στον υπολογιστή χρειάζεται υπολογιστή με Windows",
      "w.computerTime.nothing": "Δεν έχει καταγραφεί τίποτα ακόμη",
      "w.computerTime.notHere": "Αποθηκεύστε πρώτα τις ρυθμίσεις ή ενημερώστε το PhoneBox στον υπολογιστή"
    },
    "catalog": {
      "Computer time": "Χρόνος στον υπολογιστή",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Πόση ώρα χρησιμοποιήσατε κάθε εφαρμογή στον υπολογιστή: το σημερινό σύνολο, οι κύριες εφαρμογές και οι τελευταίες 7 ημέρες. Ανενεργό μέχρι να το ενεργοποιήσετε στις Ρυθμίσεις › Γενικά › Χρόνος στον υπολογιστή. Μόνο Windows.",
      "Start with": "Έναρξη με",
      "Today": "Σήμερα",
      "Last 7 days": "Τελευταίες 7 ημέρες",
      "Apps shown": "Εφαρμογές που εμφανίζονται",
      "Show the 7-day chart": "Εμφάνιση του γραφήματος 7 ημερών"
    }
  },
  "vi": {
    "strings": {
      "s.computerTime.title": "Thời gian dùng máy tính",
      "s.computerTime.enable": "Ghi lại thời gian mỗi ứng dụng ở phía trước (cho widget Thời gian dùng máy tính)",
      "s.computerTime.hint": "Chỉ lưu tên ứng dụng và thời gian mỗi ngày, trên máy tính này, trong 30 ngày: không lưu tiêu đề cửa sổ, địa chỉ hay tài liệu. Thời gian chỉ tính khi máy tính đang được dùng, không tính khi máy rảnh, bị khóa hoặc đang ngủ. Điện thoại chỉ nhận các tổng và những ứng dụng dùng nhiều nhất mà widget của nó hiển thị. Tắt mục này sẽ dừng ghi; Xóa sẽ xóa những gì đã ghi.",
      "s.computerTime.idle": "Ngừng tính sau (số phút không dùng bàn phím hoặc chuột)",
      "s.computerTime.ignore": "Ứng dụng cần bỏ qua, mỗi dòng một ứng dụng",
      "s.computerTime.ignoreHint": "Ứng dụng bị bỏ qua hoàn toàn không được ghi, và những gì đã ghi về nó sẽ bị xóa khi bạn lưu. Nhấp vào một ứng dụng đã ghi để bỏ qua:",
      "s.computerTime.ignoreApp": "Bỏ qua {app}",
      "s.computerTime.none": "Chưa ghi gì",
      "s.computerTime.clear": "Xóa thời gian đã ghi",
      "s.computerTime.clearConfirm": "Xóa toàn bộ thời gian ứng dụng đã ghi?",
      "s.computerTime.cleared": "Đã xóa thời gian đã ghi",
      "w.computerTime.title": "Thời gian dùng máy tính",
      "w.computerTime.today": "Hôm nay",
      "w.computerTime.week": "7 ngày",
      "w.computerTime.turnOn": "Bật Thời gian dùng máy tính trong Cài đặt › Chung trên máy tính",
      "w.computerTime.windowsOnly": "Thời gian dùng máy tính cần máy tính Windows",
      "w.computerTime.nothing": "Chưa ghi gì",
      "w.computerTime.notHere": "Hãy lưu cài đặt trước, hoặc cập nhật PhoneBox trên máy tính"
    },
    "catalog": {
      "Computer time": "Thời gian dùng máy tính",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Bạn đã dùng mỗi ứng dụng trên máy tính bao lâu: tổng hôm nay, các ứng dụng dùng nhiều nhất và 7 ngày qua. Tắt cho đến khi bạn bật trong Cài đặt › Chung › Thời gian dùng máy tính. Chỉ dành cho Windows.",
      "Start with": "Bắt đầu với",
      "Today": "Hôm nay",
      "Last 7 days": "7 ngày qua",
      "Apps shown": "Số ứng dụng hiển thị",
      "Show the 7-day chart": "Hiện biểu đồ 7 ngày"
    }
  },
  "zh": {
    "strings": {
      "s.computerTime.title": "电脑使用时间",
      "s.computerTime.enable": "记录每个应用在前台的时长（用于“电脑使用时间”小组件）",
      "s.computerTime.hint": "只在这台电脑上保存应用名称和每天的时长，保留 30 天：不保存窗口标题、地址或文档。只在使用电脑时计时，空闲、锁定或睡眠时不计。手机只会收到其小组件显示的总计和使用最多的应用。关闭后停止记录；“清除”会删除已记录的内容。",
      "s.computerTime.idle": "多久后停止计时（未使用键盘或鼠标的分钟数）",
      "s.computerTime.ignore": "要忽略的应用，每行一个",
      "s.computerTime.ignoreHint": "被忽略的应用完全不会被记录，保存时还会删除它已有的记录。点击已记录的应用即可忽略：",
      "s.computerTime.ignoreApp": "忽略 {app}",
      "s.computerTime.none": "还没有记录",
      "s.computerTime.clear": "清除已记录的时间",
      "s.computerTime.clearConfirm": "要删除所有已记录的应用时间吗？",
      "s.computerTime.cleared": "已删除记录的时间",
      "w.computerTime.title": "电脑使用时间",
      "w.computerTime.today": "今天",
      "w.computerTime.week": "7 天",
      "w.computerTime.turnOn": "请在电脑的 设置 › 常规 中开启电脑使用时间",
      "w.computerTime.windowsOnly": "电脑使用时间需要 Windows 电脑",
      "w.computerTime.nothing": "还没有记录",
      "w.computerTime.notHere": "请先保存设置，或更新电脑上的 PhoneBox"
    },
    "catalog": {
      "Computer time": "电脑使用时间",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "你在电脑上使用每个应用的时长：今天的总计、使用最多的应用和最近 7 天。在 设置 › 常规 › 电脑使用时间 中开启之前处于关闭状态。仅限 Windows。",
      "Start with": "初始显示",
      "Today": "今天",
      "Last 7 days": "最近 7 天",
      "Apps shown": "显示的应用数",
      "Show the 7-day chart": "显示 7 天图表"
    }
  },
  "ja": {
    "strings": {
      "s.computerTime.title": "パソコンの使用時間",
      "s.computerTime.enable": "各アプリが前面にあった時間を記録する（パソコンの使用時間ウィジェット用）",
      "s.computerTime.hint": "保存するのはアプリ名と 1 日ごとの時間だけで、このパソコンに 30 日間保存します。ウィンドウのタイトル、アドレス、文書は保存しません。時間はパソコンの使用中だけ数え、操作がないとき、ロック中、スリープ中は数えません。スマホに届くのは、ウィジェットが表示する合計とよく使ったアプリだけです。オフにすると記録が止まり、「消去」で記録を削除します。",
      "s.computerTime.idle": "数えるのをやめるまでの時間（キーボードもマウスも使わない分数）",
      "s.computerTime.ignore": "無視するアプリ（1 行に 1 つ）",
      "s.computerTime.ignoreHint": "無視したアプリは一切記録されず、それまでの記録も保存時に削除されます。記録されたアプリをクリックすると無視します：",
      "s.computerTime.ignoreApp": "{app} を無視",
      "s.computerTime.none": "まだ記録がありません",
      "s.computerTime.clear": "記録した時間を消去",
      "s.computerTime.clearConfirm": "記録したアプリの時間をすべて削除しますか？",
      "s.computerTime.cleared": "記録した時間を削除しました",
      "w.computerTime.title": "パソコンの使用時間",
      "w.computerTime.today": "今日",
      "w.computerTime.week": "7 日間",
      "w.computerTime.turnOn": "パソコンの 設定 › 一般 で パソコンの使用時間 をオンにしてください",
      "w.computerTime.windowsOnly": "パソコンの使用時間には Windows パソコンが必要です",
      "w.computerTime.nothing": "まだ記録がありません",
      "w.computerTime.notHere": "先に設定を保存するか、パソコンの PhoneBox を更新してください"
    },
    "catalog": {
      "Computer time": "パソコンの使用時間",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "パソコンで各アプリを使った時間：今日の合計、よく使ったアプリ、過去 7 日間。設定 › 一般 › パソコンの使用時間 でオンにするまではオフです。Windows のみ。",
      "Start with": "最初の表示",
      "Today": "今日",
      "Last 7 days": "過去 7 日間",
      "Apps shown": "表示するアプリの数",
      "Show the 7-day chart": "7 日間のグラフを表示"
    }
  },
  "ko": {
    "strings": {
      "s.computerTime.title": "컴퓨터 사용 시간",
      "s.computerTime.enable": "각 앱이 앞에 있던 시간 기록(컴퓨터 사용 시간 위젯용)",
      "s.computerTime.hint": "앱 이름과 하루 사용 시간만 이 컴퓨터에 30일 동안 보관합니다. 창 제목, 주소, 문서는 보관하지 않습니다. 시간은 컴퓨터를 사용하는 동안에만 세고, 유휴 상태이거나 잠겨 있거나 절전 중일 때는 세지 않습니다. 휴대폰은 위젯이 보여 주는 합계와 많이 쓴 앱만 받습니다. 끄면 기록이 멈추고, 지우기는 기록된 내용을 삭제합니다.",
      "s.computerTime.idle": "시간 세기를 멈출 시점(키보드나 마우스를 쓰지 않은 시간, 분)",
      "s.computerTime.ignore": "무시할 앱, 한 줄에 하나씩",
      "s.computerTime.ignoreHint": "무시한 앱은 전혀 기록되지 않으며, 저장하면 이미 기록된 내용도 삭제됩니다. 기록된 앱을 클릭하면 무시합니다:",
      "s.computerTime.ignoreApp": "{app} 무시",
      "s.computerTime.none": "아직 기록이 없습니다",
      "s.computerTime.clear": "기록된 시간 지우기",
      "s.computerTime.clearConfirm": "기록된 앱 시간을 모두 삭제할까요?",
      "s.computerTime.cleared": "기록된 시간을 삭제했습니다",
      "w.computerTime.title": "컴퓨터 사용 시간",
      "w.computerTime.today": "오늘",
      "w.computerTime.week": "7일",
      "w.computerTime.turnOn": "컴퓨터의 설정 › 일반에서 컴퓨터 사용 시간을 켜세요",
      "w.computerTime.windowsOnly": "컴퓨터 사용 시간에는 Windows 컴퓨터가 필요합니다",
      "w.computerTime.nothing": "아직 기록이 없습니다",
      "w.computerTime.notHere": "먼저 설정을 저장하거나 컴퓨터의 PhoneBox를 업데이트하세요"
    },
    "catalog": {
      "Computer time": "컴퓨터 사용 시간",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "컴퓨터에서 각 앱을 사용한 시간: 오늘 합계, 많이 쓴 앱, 최근 7일. 설정 › 일반 › 컴퓨터 사용 시간에서 켤 때까지 꺼져 있습니다. Windows 전용.",
      "Start with": "처음 표시",
      "Today": "오늘",
      "Last 7 days": "최근 7일",
      "Apps shown": "표시할 앱 수",
      "Show the 7-day chart": "7일 차트 표시"
    }
  },
  "id": {
    "strings": {
      "s.computerTime.title": "Waktu komputer",
      "s.computerTime.enable": "Catat berapa lama tiap aplikasi berada di depan (untuk widget Waktu komputer)",
      "s.computerTime.hint": "Hanya nama aplikasi dan waktu per hari yang disimpan, di komputer ini, selama 30 hari: tanpa judul jendela, alamat, atau dokumen. Waktu dihitung saat komputer dipakai, bukan saat menganggur, terkunci, atau tidur. Ponsel hanya menerima total dan aplikasi teratas yang ditampilkan widget-nya. Menonaktifkannya menghentikan pencatatan; Hapus menghapus yang sudah dicatat.",
      "s.computerTime.idle": "Berhenti menghitung setelah (menit tanpa keyboard atau mouse)",
      "s.computerTime.ignore": "Aplikasi yang diabaikan, satu per baris",
      "s.computerTime.ignoreHint": "Aplikasi yang diabaikan sama sekali tidak dicatat, dan catatan sebelumnya dihapus saat Anda menyimpan. Klik aplikasi yang tercatat untuk mengabaikannya:",
      "s.computerTime.ignoreApp": "Abaikan {app}",
      "s.computerTime.none": "Belum ada yang dicatat",
      "s.computerTime.clear": "Hapus waktu yang dicatat",
      "s.computerTime.clearConfirm": "Hapus semua waktu aplikasi yang dicatat?",
      "s.computerTime.cleared": "Waktu yang dicatat telah dihapus",
      "w.computerTime.title": "Waktu komputer",
      "w.computerTime.today": "Hari ini",
      "w.computerTime.week": "7 hari",
      "w.computerTime.turnOn": "Aktifkan Waktu komputer di Pengaturan › Umum di komputer",
      "w.computerTime.windowsOnly": "Waktu komputer memerlukan komputer Windows",
      "w.computerTime.nothing": "Belum ada yang dicatat",
      "w.computerTime.notHere": "Simpan pengaturan dulu, atau perbarui PhoneBox di komputer"
    },
    "catalog": {
      "Computer time": "Waktu komputer",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Berapa lama Anda memakai tiap aplikasi di komputer: total hari ini, aplikasi teratas, dan 7 hari terakhir. Nonaktif sampai Anda mengaktifkannya di Pengaturan › Umum › Waktu komputer. Hanya Windows.",
      "Start with": "Mulai dengan",
      "Today": "Hari ini",
      "Last 7 days": "7 hari terakhir",
      "Apps shown": "Aplikasi yang ditampilkan",
      "Show the 7-day chart": "Tampilkan grafik 7 hari"
    }
  },
  "th": {
    "strings": {
      "s.computerTime.title": "เวลาใช้คอมพิวเตอร์",
      "s.computerTime.enable": "บันทึกว่าแต่ละแอปอยู่ด้านหน้านานเท่าไร (สำหรับวิดเจ็ตเวลาใช้คอมพิวเตอร์)",
      "s.computerTime.hint": "เก็บเฉพาะชื่อแอปและเวลาต่อวัน บนคอมพิวเตอร์เครื่องนี้ เป็นเวลา 30 วัน: ไม่เก็บชื่อหน้าต่าง ที่อยู่ หรือเอกสาร นับเวลาเฉพาะขณะใช้คอมพิวเตอร์ ไม่นับเมื่อไม่มีการใช้งาน ล็อกอยู่ หรือหลับ โทรศัพท์จะได้รับเฉพาะยอดรวมและแอปที่ใช้มากที่สุดที่วิดเจ็ตแสดง การปิดจะหยุดบันทึก ส่วนล้างจะลบสิ่งที่บันทึกไว้",
      "s.computerTime.idle": "หยุดนับหลังจาก (นาทีที่ไม่ได้ใช้แป้นพิมพ์หรือเมาส์)",
      "s.computerTime.ignore": "แอปที่ละเว้น บรรทัดละหนึ่งแอป",
      "s.computerTime.ignoreHint": "แอปที่ถูกละเว้นจะไม่ถูกบันทึกเลย และข้อมูลเดิมของแอปจะถูกลบเมื่อคุณบันทึกการตั้งค่า คลิกแอปที่บันทึกไว้เพื่อละเว้น:",
      "s.computerTime.ignoreApp": "ละเว้น {app}",
      "s.computerTime.none": "ยังไม่มีการบันทึก",
      "s.computerTime.clear": "ล้างเวลาที่บันทึกไว้",
      "s.computerTime.clearConfirm": "ลบเวลาแอปที่บันทึกไว้ทั้งหมดหรือไม่",
      "s.computerTime.cleared": "ลบเวลาที่บันทึกไว้แล้ว",
      "w.computerTime.title": "เวลาใช้คอมพิวเตอร์",
      "w.computerTime.today": "วันนี้",
      "w.computerTime.week": "7 วัน",
      "w.computerTime.turnOn": "เปิดเวลาใช้คอมพิวเตอร์ใน การตั้งค่า › ทั่วไป บนคอมพิวเตอร์",
      "w.computerTime.windowsOnly": "เวลาใช้คอมพิวเตอร์ต้องใช้คอมพิวเตอร์ Windows",
      "w.computerTime.nothing": "ยังไม่มีการบันทึก",
      "w.computerTime.notHere": "บันทึกการตั้งค่าก่อน หรืออัปเดต PhoneBox บนคอมพิวเตอร์"
    },
    "catalog": {
      "Computer time": "เวลาใช้คอมพิวเตอร์",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "คุณใช้แต่ละแอปบนคอมพิวเตอร์นานเท่าไร: ยอดรวมวันนี้ แอปที่ใช้มากที่สุด และ 7 วันล่าสุด ปิดอยู่จนกว่าคุณจะเปิดใน การตั้งค่า › ทั่วไป › เวลาใช้คอมพิวเตอร์ เฉพาะ Windows",
      "Start with": "เริ่มด้วย",
      "Today": "วันนี้",
      "Last 7 days": "7 วันล่าสุด",
      "Apps shown": "จำนวนแอปที่แสดง",
      "Show the 7-day chart": "แสดงกราฟ 7 วัน"
    }
  },
  "uk": {
    "strings": {
      "s.computerTime.title": "Час за комп’ютером",
      "s.computerTime.enable": "Записувати, скільки часу кожна програма на передньому плані (для віджета «Час за комп’ютером»)",
      "s.computerTime.hint": "Зберігаються лише назви програм і час за день, на цьому комп’ютері, 30 днів: без заголовків вікон, адрес і документів. Час рахується, поки комп’ютером користуються, а не коли він бездіяльний, заблокований або спить. Телефон отримує лише підсумки та головні програми, які показує його віджет. Вимкнення зупиняє запис; «Очистити» видаляє записане.",
      "s.computerTime.idle": "Припиняти відлік через (хвилин без клавіатури та миші)",
      "s.computerTime.ignore": "Програми, які ігнорувати, по одній у рядку",
      "s.computerTime.ignoreHint": "Ігнорована програма не записується зовсім, а вже записане про неї видаляється під час збереження. Натисніть записану програму, щоб ігнорувати її:",
      "s.computerTime.ignoreApp": "Ігнорувати {app}",
      "s.computerTime.none": "Ще нічого не записано",
      "s.computerTime.clear": "Очистити записаний час",
      "s.computerTime.clearConfirm": "Видалити весь записаний час програм?",
      "s.computerTime.cleared": "Записаний час видалено",
      "w.computerTime.title": "Час за комп’ютером",
      "w.computerTime.today": "Сьогодні",
      "w.computerTime.week": "7 днів",
      "w.computerTime.turnOn": "Увімкніть «Час за комп’ютером» у розділі Налаштування › Загальні на комп’ютері",
      "w.computerTime.windowsOnly": "Для «Часу за комп’ютером» потрібен комп’ютер із Windows",
      "w.computerTime.nothing": "Ще нічого не записано",
      "w.computerTime.notHere": "Спочатку збережіть налаштування або оновіть PhoneBox на комп’ютері"
    },
    "catalog": {
      "Computer time": "Час за комп’ютером",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Скільки часу ви користувалися кожною програмою на комп’ютері: підсумок за сьогодні, головні програми та останні 7 днів. Вимкнено, доки ви не ввімкнете це в розділі Налаштування › Загальні › Час за комп’ютером. Лише Windows.",
      "Start with": "Починати з",
      "Today": "Сьогодні",
      "Last 7 days": "Останні 7 днів",
      "Apps shown": "Скільки програм показувати",
      "Show the 7-day chart": "Показувати графік за 7 днів"
    }
  },
  "hi": {
    "strings": {
      "s.computerTime.title": "कंप्यूटर समय",
      "s.computerTime.enable": "रिकॉर्ड करें कि हर ऐप कितनी देर सामने रहता है (कंप्यूटर समय विजेट के लिए)",
      "s.computerTime.hint": "केवल ऐप के नाम और प्रतिदिन का समय इसी कंप्यूटर पर 30 दिन तक रखा जाता है: विंडो के शीर्षक, पते या दस्तावेज़ नहीं। समय तभी गिना जाता है जब कंप्यूटर इस्तेमाल में हो, निष्क्रिय, लॉक या स्लीप में होने पर नहीं। फ़ोन को केवल वही कुल समय और मुख्य ऐप मिलते हैं जो उसका विजेट दिखाता है। इसे बंद करने से रिकॉर्डिंग रुक जाती है; साफ़ करें से रिकॉर्ड किया गया सब हट जाता है।",
      "s.computerTime.idle": "इतने समय बाद गिनना बंद करें (कीबोर्ड या माउस के बिना मिनट)",
      "s.computerTime.ignore": "अनदेखा किए जाने वाले ऐप, हर पंक्ति में एक",
      "s.computerTime.ignoreHint": "अनदेखा किया गया ऐप बिल्कुल रिकॉर्ड नहीं होता, और सहेजने पर उसका पहले का रिकॉर्ड हटा दिया जाता है। अनदेखा करने के लिए किसी रिकॉर्ड किए गए ऐप पर क्लिक करें:",
      "s.computerTime.ignoreApp": "{app} को अनदेखा करें",
      "s.computerTime.none": "अभी कुछ रिकॉर्ड नहीं हुआ",
      "s.computerTime.clear": "रिकॉर्ड किया गया समय साफ़ करें",
      "s.computerTime.clearConfirm": "रिकॉर्ड किया गया सभी ऐप का समय हटाएँ?",
      "s.computerTime.cleared": "रिकॉर्ड किया गया समय हटा दिया गया",
      "w.computerTime.title": "कंप्यूटर समय",
      "w.computerTime.today": "आज",
      "w.computerTime.week": "7 दिन",
      "w.computerTime.turnOn": "कंप्यूटर पर सेटिंग्स › सामान्य में कंप्यूटर समय चालू करें",
      "w.computerTime.windowsOnly": "कंप्यूटर समय के लिए Windows कंप्यूटर चाहिए",
      "w.computerTime.nothing": "अभी कुछ रिकॉर्ड नहीं हुआ",
      "w.computerTime.notHere": "पहले सेटिंग्स सहेजें, या कंप्यूटर पर PhoneBox अपडेट करें"
    },
    "catalog": {
      "Computer time": "कंप्यूटर समय",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "आपने कंप्यूटर पर हर ऐप कितनी देर इस्तेमाल किया: आज का कुल समय, सबसे ज़्यादा इस्तेमाल हुए ऐप और पिछले 7 दिन। सेटिंग्स › सामान्य › कंप्यूटर समय में चालू करने तक बंद रहता है। केवल Windows।",
      "Start with": "शुरुआत में दिखाएँ",
      "Today": "आज",
      "Last 7 days": "पिछले 7 दिन",
      "Apps shown": "दिखाए जाने वाले ऐप",
      "Show the 7-day chart": "7 दिन का चार्ट दिखाएँ"
    }
  },
  "cs": {
    "strings": {
      "s.computerTime.title": "Čas u počítače",
      "s.computerTime.enable": "Zaznamenávat, jak dlouho je každá aplikace v popředí (pro widget Čas u počítače)",
      "s.computerTime.hint": "Ukládají se jen názvy aplikací a čas za den, v tomto počítači, po dobu 30 dní: žádné titulky oken, adresy ani dokumenty. Čas se počítá, když se počítač používá, ne když je nečinný, zamčený nebo v režimu spánku. Telefon dostane jen součty a nejpoužívanější aplikace, které jeho widget ukazuje. Vypnutím se záznam zastaví; Vymazat smaže, co bylo zaznamenáno.",
      "s.computerTime.idle": "Přestat počítat po (minuty bez klávesnice a myši)",
      "s.computerTime.ignore": "Ignorované aplikace, jedna na řádek",
      "s.computerTime.ignoreHint": "Ignorovaná aplikace se vůbec nezaznamenává a její dosavadní záznamy se při uložení smažou. Kliknutím na zaznamenanou aplikaci ji začnete ignorovat:",
      "s.computerTime.ignoreApp": "Ignorovat {app}",
      "s.computerTime.none": "Zatím nic nezaznamenáno",
      "s.computerTime.clear": "Vymazat zaznamenané časy",
      "s.computerTime.clearConfirm": "Smazat všechny zaznamenané časy aplikací?",
      "s.computerTime.cleared": "Zaznamenané časy smazány",
      "w.computerTime.title": "Čas u počítače",
      "w.computerTime.today": "Dnes",
      "w.computerTime.week": "7 dní",
      "w.computerTime.turnOn": "Zapněte Čas u počítače v Nastavení › Obecné na počítači",
      "w.computerTime.windowsOnly": "Čas u počítače vyžaduje počítač s Windows",
      "w.computerTime.nothing": "Zatím nic nezaznamenáno",
      "w.computerTime.notHere": "Nejprve uložte nastavení, nebo aktualizujte PhoneBox v počítači"
    },
    "catalog": {
      "Computer time": "Čas u počítače",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "Jak dlouho jste na počítači používali jednotlivé aplikace: dnešní součet, nejpoužívanější aplikace a posledních 7 dní. Vypnuto, dokud to nezapnete v Nastavení › Obecné › Čas u počítače. Jen Windows.",
      "Start with": "Začít s",
      "Today": "Dnes",
      "Last 7 days": "Posledních 7 dní",
      "Apps shown": "Počet zobrazených aplikací",
      "Show the 7-day chart": "Zobrazit graf 7 dní"
    }
  },
  "ar": {
    "strings": {
      "s.computerTime.title": "وقت الحاسوب",
      "s.computerTime.enable": "تسجيل مدة بقاء كل تطبيق في المقدمة (لأداة وقت الحاسوب)",
      "s.computerTime.hint": "تُحفظ أسماء التطبيقات والوقت لكل يوم فقط، على هذا الحاسوب، لمدة 30 يومًا: بلا عناوين نوافذ أو عناوين مواقع أو مستندات. يُحسب الوقت أثناء استخدام الحاسوب، لا عندما يكون خاملًا أو مقفلًا أو في وضع السكون. لا يتلقى الهاتف سوى الإجماليات وأكثر التطبيقات استخدامًا التي تعرضها أداته. إيقاف هذا الخيار يوقف التسجيل، والمسح يحذف ما سُجّل.",
      "s.computerTime.idle": "التوقف عن الحساب بعد (دقائق دون لوحة المفاتيح أو الفأرة)",
      "s.computerTime.ignore": "التطبيقات المتجاهَلة، واحد في كل سطر",
      "s.computerTime.ignoreHint": "لا يُسجَّل التطبيق المتجاهَل إطلاقًا، ويُحذف ما سُجّل عنه عند الحفظ. انقر على تطبيق مسجَّل لتجاهله:",
      "s.computerTime.ignoreApp": "تجاهل {app}",
      "s.computerTime.none": "لم يُسجَّل شيء بعد",
      "s.computerTime.clear": "مسح الأوقات المسجّلة",
      "s.computerTime.clearConfirm": "هل تريد حذف كل أوقات التطبيقات المسجّلة؟",
      "s.computerTime.cleared": "حُذفت الأوقات المسجّلة",
      "w.computerTime.title": "وقت الحاسوب",
      "w.computerTime.today": "اليوم",
      "w.computerTime.week": "7 أيام",
      "w.computerTime.turnOn": "فعّل وقت الحاسوب من الإعدادات › عام على الحاسوب",
      "w.computerTime.windowsOnly": "يحتاج وقت الحاسوب إلى حاسوب Windows",
      "w.computerTime.nothing": "لم يُسجَّل شيء بعد",
      "w.computerTime.notHere": "احفظ الإعدادات أولًا، أو حدّث PhoneBox على الحاسوب"
    },
    "catalog": {
      "Computer time": "وقت الحاسوب",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "كم من الوقت استخدمت كل تطبيق على الحاسوب: إجمالي اليوم، وأكثر التطبيقات استخدامًا، وآخر 7 أيام. متوقف حتى تفعّله من الإعدادات › عام › وقت الحاسوب. يعمل على Windows فقط.",
      "Start with": "البدء بـ",
      "Today": "اليوم",
      "Last 7 days": "آخر 7 أيام",
      "Apps shown": "عدد التطبيقات المعروضة",
      "Show the 7-day chart": "إظهار مخطط الأيام السبعة"
    }
  },
  "zh-Hant": {
    "strings": {
      "s.computerTime.title": "電腦使用時間",
      "s.computerTime.enable": "記錄每個應用程式在前景的時間（供「電腦使用時間」小工具使用）",
      "s.computerTime.hint": "只在這台電腦上保存應用程式名稱和每天的時間，保留 30 天：不保存視窗標題、網址或文件。只在使用電腦時計時，閒置、鎖定或睡眠時不計。手機只會收到其小工具顯示的總計和最常用的應用程式。關閉後停止記錄；「清除」會刪除已記錄的內容。",
      "s.computerTime.idle": "多久後停止計時（未使用鍵盤或滑鼠的分鐘數）",
      "s.computerTime.ignore": "要忽略的應用程式，每行一個",
      "s.computerTime.ignoreHint": "被忽略的應用程式完全不會被記錄，儲存時也會刪除它已有的記錄。點一下已記錄的應用程式即可忽略：",
      "s.computerTime.ignoreApp": "忽略 {app}",
      "s.computerTime.none": "尚無記錄",
      "s.computerTime.clear": "清除已記錄的時間",
      "s.computerTime.clearConfirm": "要刪除所有已記錄的應用程式時間嗎？",
      "s.computerTime.cleared": "已刪除記錄的時間",
      "w.computerTime.title": "電腦使用時間",
      "w.computerTime.today": "今天",
      "w.computerTime.week": "7 天",
      "w.computerTime.turnOn": "請在電腦的 設定 › 一般 中開啟電腦使用時間",
      "w.computerTime.windowsOnly": "電腦使用時間需要 Windows 電腦",
      "w.computerTime.nothing": "尚無記錄",
      "w.computerTime.notHere": "請先儲存設定，或更新電腦上的 PhoneBox"
    },
    "catalog": {
      "Computer time": "電腦使用時間",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "你在電腦上使用每個應用程式的時間：今天的總計、最常用的應用程式和最近 7 天。在 設定 › 一般 › 電腦使用時間 中開啟之前處於關閉狀態。僅限 Windows。",
      "Start with": "初始顯示",
      "Today": "今天",
      "Last 7 days": "最近 7 天",
      "Apps shown": "顯示的應用程式數",
      "Show the 7-day chart": "顯示 7 天圖表"
    }
  },
  "fa": {
    "strings": {
      "s.computerTime.title": "زمان استفاده از رایانه",
      "s.computerTime.enable": "ثبت مدت فعال بودن هر برنامه در پیش‌زمینه (برای ویجت زمان استفاده از رایانه)",
      "s.computerTime.hint": "فقط نام برنامه‌ها و زمان روزانه، روی همین رایانه، به مدت ۳۰ روز نگه داشته می‌شوند: بدون عنوان پنجره، نشانی وب یا سند. زمان هنگام کار با رایانه شمرده می‌شود، نه در بیکاری، قفل یا خواب. گوشی فقط مجموع و برنامه‌های برتر را می‌گیرد. خاموش کردن آن ثبت را متوقف و پاک کردن داده‌های ثبت‌شده را حذف می‌کند.",
      "s.computerTime.idle": "توقف شمارش پس از (دقیقه بدون صفحه‌کلید یا ماوس)",
      "s.computerTime.ignore": "برنامه‌های نادیده‌گرفته‌شده، در هر خط یکی",
      "s.computerTime.ignoreHint": "برنامه نادیده‌گرفته‌شده اصلاً ثبت نمی‌شود و موارد ثبت‌شده قبلی‌اش هنگام ذخیره پاک می‌شوند. برای نادیده گرفتن روی یک برنامه ثبت‌شده کلیک کنید:",
      "s.computerTime.ignoreApp": "نادیده گرفتن {app}",
      "s.computerTime.none": "هنوز چیزی ثبت نشده",
      "s.computerTime.clear": "پاک کردن زمان‌های ثبت‌شده",
      "s.computerTime.clearConfirm": "همه زمان‌های ثبت‌شده برنامه‌ها پاک شوند؟",
      "s.computerTime.cleared": "زمان‌های ثبت‌شده پاک شدند",
      "w.computerTime.title": "زمان رایانه",
      "w.computerTime.today": "امروز",
      "w.computerTime.week": "۷ روز",
      "w.computerTime.turnOn": "زمان استفاده از رایانه را در تنظیمات › عمومی روی رایانه روشن کنید",
      "w.computerTime.windowsOnly": "زمان استفاده از رایانه نیازمند رایانه Windows است",
      "w.computerTime.nothing": "هنوز چیزی ثبت نشده",
      "w.computerTime.notHere": "ابتدا تنظیمات را ذخیره کنید یا PhoneBox را روی رایانه به‌روزرسانی کنید"
    },
    "catalog": {
      "Computer time": "زمان استفاده از رایانه",
      "How long you used each app on the computer: today's total, the top apps and the last 7 days. Off until you switch it on in Settings › General › Computer time. Windows only.": "مدت استفاده شما از هر برنامه روی رایانه: مجموع امروز، برنامه‌های برتر و ۷ روز گذشته. تا زمانی که در تنظیمات › عمومی › زمان استفاده از رایانه روشنش نکنید خاموش است. فقط Windows.",
      "Start with": "شروع با",
      "Today": "امروز",
      "Last 7 days": "۷ روز گذشته",
      "Apps shown": "تعداد برنامه‌های نمایشی",
      "Show the 7-day chart": "نمایش نمودار ۷ روزه"
    }
  }
}));
