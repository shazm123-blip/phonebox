// PhoneBox interface translations for Settings › Phones › Disconnect and Allow (#1376). See docs/DEVELOPMENT.md for the
// locale checks. Loads after locale-zz-night.js and uses its deep merge (check-release.py parses the literal below).
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "en": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Phone disconnected, but its USB block could not be saved: after the agent restarts, its USB key is accepted again",
      "s.phones.disconnect": "Disconnect",
      "s.phones.disconnectConfirm": "Disconnect this phone and block it from connecting again until you allow it?\n\nThis also changes the Wi-Fi key: every other phone on Wi-Fi will need to pair again.",
      "s.phones.disconnected": "Phone disconnected",
      "s.phones.allowed": "Phone allowed to reconnect",
      "s.phones.actionFailed": "Action failed",
      "s.phones.blockedTitle": "Disconnected phones",
      "s.phones.blockedHint": "Blocked from connecting until allowed again.",
      "s.phones.allow": "Allow"
    }
  },
  "tr": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefonun bağlantısı kesildi, ancak USB engeli kaydedilemedi: ajan yeniden başladıktan sonra USB anahtarı yeniden kabul edilir",
      "s.phones.disconnect": "Bağlantıyı kes",
      "s.phones.disconnectConfirm": "Bu telefonun bağlantısı kesilsin ve siz izin verene kadar yeniden bağlanması engellensin mi?\n\nBu, Wi-Fi anahtarını da değiştirir: Wi-Fi üzerindeki diğer tüm telefonların yeniden eşlenmesi gerekir.",
      "s.phones.disconnected": "Telefonun bağlantısı kesildi",
      "s.phones.allowed": "Telefonun yeniden bağlanmasına izin verildi",
      "s.phones.actionFailed": "İşlem başarısız oldu",
      "s.phones.blockedTitle": "Bağlantısı kesilen telefonlar",
      "s.phones.blockedHint": "Yeniden izin verilene kadar bağlanması engellendi.",
      "s.phones.allow": "İzin ver"
    }
  },
  "de": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefon getrennt, aber seine USB-Sperre konnte nicht gespeichert werden: Nach einem Neustart des Agents wird sein USB-Schlüssel wieder angenommen",
      "s.phones.disconnect": "Trennen",
      "s.phones.disconnectConfirm": "Dieses Telefon trennen und erneute Verbindungen blockieren, bis du es wieder erlaubst?\n\nDabei ändert sich auch der WLAN-Schlüssel: Alle anderen Telefone im WLAN müssen neu gekoppelt werden.",
      "s.phones.disconnected": "Telefon getrennt",
      "s.phones.allowed": "Telefon darf sich wieder verbinden",
      "s.phones.actionFailed": "Aktion fehlgeschlagen",
      "s.phones.blockedTitle": "Getrennte Telefone",
      "s.phones.blockedHint": "Blockiert, bis es wieder erlaubt wird.",
      "s.phones.allow": "Erlauben"
    }
  },
  "fr": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Téléphone déconnecté, mais son blocage USB n’a pas pu être enregistré : après le redémarrage de l’agent, sa clé USB est de nouveau acceptée",
      "s.phones.disconnect": "Déconnecter",
      "s.phones.disconnectConfirm": "Déconnecter ce téléphone et l’empêcher de se reconnecter jusqu’à ce que vous l’autorisiez ?\n\nCela change aussi la clé Wi-Fi : tous les autres téléphones en Wi-Fi devront être appairés à nouveau.",
      "s.phones.disconnected": "Téléphone déconnecté",
      "s.phones.allowed": "Téléphone autorisé à se reconnecter",
      "s.phones.actionFailed": "Échec de l’action",
      "s.phones.blockedTitle": "Téléphones déconnectés",
      "s.phones.blockedHint": "Bloqué jusqu’à une nouvelle autorisation.",
      "s.phones.allow": "Autoriser"
    }
  },
  "es": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Teléfono desconectado, pero no se pudo guardar su bloqueo USB: tras reiniciar el agente, su clave USB se acepta de nuevo",
      "s.phones.disconnect": "Desconectar",
      "s.phones.disconnectConfirm": "¿Desconectar este teléfono y bloquear que vuelva a conectarse hasta que lo permitas?\n\nEsto también cambia la clave Wi-Fi: todos los demás teléfonos por Wi-Fi tendrán que emparejarse de nuevo.",
      "s.phones.disconnected": "Teléfono desconectado",
      "s.phones.allowed": "Teléfono autorizado a reconectarse",
      "s.phones.actionFailed": "La acción falló",
      "s.phones.blockedTitle": "Teléfonos desconectados",
      "s.phones.blockedHint": "Bloqueado hasta que se vuelva a permitir.",
      "s.phones.allow": "Permitir"
    }
  },
  "it": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefono disconnesso, ma non è stato possibile salvare il suo blocco USB: dopo il riavvio dell’agente, la sua chiave USB viene di nuovo accettata",
      "s.phones.disconnect": "Disconnetti",
      "s.phones.disconnectConfirm": "Disconnettere questo telefono e impedirgli di ricollegarsi finché non lo consenti?\n\nCambia anche la chiave Wi-Fi: tutti gli altri telefoni in Wi-Fi dovranno essere abbinati di nuovo.",
      "s.phones.disconnected": "Telefono disconnesso",
      "s.phones.allowed": "Il telefono può ricollegarsi",
      "s.phones.actionFailed": "Azione non riuscita",
      "s.phones.blockedTitle": "Telefoni disconnessi",
      "s.phones.blockedHint": "Bloccato finché non viene consentito di nuovo.",
      "s.phones.allow": "Consenti"
    }
  },
  "pt": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefone desligado, mas não foi possível guardar o bloqueio USB: depois de o agente reiniciar, a sua chave USB volta a ser aceite",
      "s.phones.disconnect": "Desligar",
      "s.phones.disconnectConfirm": "Desligar este telemóvel e impedir que volte a ligar-se até que o permita?\n\nIsto também muda a chave Wi-Fi: todos os outros telemóveis em Wi-Fi terão de ser emparelhados de novo.",
      "s.phones.disconnected": "Telemóvel desligado",
      "s.phones.allowed": "Telemóvel autorizado a voltar a ligar-se",
      "s.phones.actionFailed": "A ação falhou",
      "s.phones.blockedTitle": "Telemóveis desligados",
      "s.phones.blockedHint": "Bloqueado até ser permitido novamente.",
      "s.phones.allow": "Permitir"
    }
  },
  "pt-BR": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefone desconectado, mas não foi possível salvar o bloqueio USB: depois que o agente reiniciar, a chave USB dele volta a ser aceita",
      "s.phones.disconnect": "Desconectar",
      "s.phones.disconnectConfirm": "Desconectar este celular e impedir que ele se conecte de novo até você permitir?\n\nIsso também muda a chave do Wi-Fi: todos os outros celulares no Wi-Fi precisarão ser pareados de novo.",
      "s.phones.disconnected": "Celular desconectado",
      "s.phones.allowed": "Celular autorizado a se reconectar",
      "s.phones.actionFailed": "A ação falhou",
      "s.phones.blockedTitle": "Celulares desconectados",
      "s.phones.blockedHint": "Bloqueado até ser permitido de novo.",
      "s.phones.allow": "Permitir"
    }
  },
  "ro": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefon deconectat, dar blocarea USB nu a putut fi salvată: după repornirea agentului, cheia sa USB este acceptată din nou",
      "s.phones.disconnect": "Deconectează",
      "s.phones.disconnectConfirm": "Deconectezi acest telefon și îl blochezi până când îl permiți din nou?\n\nAceasta schimbă și cheia Wi-Fi: toate celelalte telefoane pe Wi-Fi vor trebui asociate din nou.",
      "s.phones.disconnected": "Telefon deconectat",
      "s.phones.allowed": "Telefonul se poate reconecta",
      "s.phones.actionFailed": "Acțiunea a eșuat",
      "s.phones.blockedTitle": "Telefoane deconectate",
      "s.phones.blockedHint": "Blocat până când este permis din nou.",
      "s.phones.allow": "Permite"
    }
  },
  "nl": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefoon losgekoppeld, maar de USB-blokkering kon niet worden opgeslagen: na een herstart van de agent wordt de USB-sleutel weer geaccepteerd",
      "s.phones.disconnect": "Loskoppelen",
      "s.phones.disconnectConfirm": "Deze telefoon loskoppelen en blokkeren tot je hem weer toestaat?\n\nDit verandert ook de wifi-sleutel: alle andere telefoons via wifi moeten opnieuw koppelen.",
      "s.phones.disconnected": "Telefoon losgekoppeld",
      "s.phones.allowed": "Telefoon mag weer verbinden",
      "s.phones.actionFailed": "Actie mislukt",
      "s.phones.blockedTitle": "Losgekoppelde telefoons",
      "s.phones.blockedHint": "Geblokkeerd tot hij weer wordt toegestaan.",
      "s.phones.allow": "Toestaan"
    }
  },
  "pl": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefon odłączony, ale nie udało się zapisać blokady USB: po ponownym uruchomieniu agenta jego klucz USB znów zostanie przyjęty",
      "s.phones.disconnect": "Rozłącz",
      "s.phones.disconnectConfirm": "Rozłączyć ten telefon i blokować ponowne połączenie, dopóki na nie nie zezwolisz?\n\nZmienia to też klucz Wi-Fi: wszystkie inne telefony w Wi-Fi trzeba będzie sparować ponownie.",
      "s.phones.disconnected": "Telefon rozłączony",
      "s.phones.allowed": "Telefon może połączyć się ponownie",
      "s.phones.actionFailed": "Działanie nie powiodło się",
      "s.phones.blockedTitle": "Rozłączone telefony",
      "s.phones.blockedHint": "Zablokowany, dopóki nie zostanie ponownie dopuszczony.",
      "s.phones.allow": "Zezwól"
    }
  },
  "ru": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Телефон отключён, но его блокировку USB не удалось сохранить: после перезапуска агента его USB-ключ снова будет принят",
      "s.phones.disconnect": "Отключить",
      "s.phones.disconnectConfirm": "Отключить этот телефон и запретить ему подключаться, пока вы не разрешите?\n\nЭто также меняет ключ Wi-Fi: все остальные телефоны по Wi-Fi нужно будет связать заново.",
      "s.phones.disconnected": "Телефон отключён",
      "s.phones.allowed": "Телефону разрешено подключиться снова",
      "s.phones.actionFailed": "Не удалось выполнить действие",
      "s.phones.blockedTitle": "Отключённые телефоны",
      "s.phones.blockedHint": "Подключение запрещено, пока не будет разрешено снова.",
      "s.phones.allow": "Разрешить"
    }
  },
  "el": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Το τηλέφωνο αποσυνδέθηκε, αλλά ο αποκλεισμός USB δεν αποθηκεύτηκε: μετά την επανεκκίνηση του agent, το κλειδί USB του γίνεται ξανά δεκτό",
      "s.phones.disconnect": "Αποσύνδεση",
      "s.phones.disconnectConfirm": "Αποσύνδεση αυτού του τηλεφώνου και αποκλεισμός νέας σύνδεσης μέχρι να το επιτρέψετε;\n\nΑυτό αλλάζει επίσης το κλειδί Wi-Fi: όλα τα άλλα τηλέφωνα στο Wi-Fi θα πρέπει να συζευχθούν ξανά.",
      "s.phones.disconnected": "Το τηλέφωνο αποσυνδέθηκε",
      "s.phones.allowed": "Επιτρέπεται ξανά η σύνδεση του τηλεφώνου",
      "s.phones.actionFailed": "Η ενέργεια απέτυχε",
      "s.phones.blockedTitle": "Αποσυνδεδεμένα τηλέφωνα",
      "s.phones.blockedHint": "Αποκλεισμένο μέχρι να επιτραπεί ξανά.",
      "s.phones.allow": "Να επιτρέπεται"
    }
  },
  "vi": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Đã ngắt kết nối điện thoại, nhưng không lưu được lệnh chặn USB: sau khi agent khởi động lại, khóa USB của nó sẽ được chấp nhận lại",
      "s.phones.disconnect": "Ngắt kết nối",
      "s.phones.disconnectConfirm": "Ngắt kết nối điện thoại này và chặn nó kết nối lại cho đến khi bạn cho phép?\n\nThao tác này cũng đổi khóa Wi-Fi: mọi điện thoại khác qua Wi-Fi sẽ phải ghép nối lại.",
      "s.phones.disconnected": "Đã ngắt kết nối điện thoại",
      "s.phones.allowed": "Đã cho phép điện thoại kết nối lại",
      "s.phones.actionFailed": "Thao tác thất bại",
      "s.phones.blockedTitle": "Điện thoại đã ngắt kết nối",
      "s.phones.blockedHint": "Bị chặn kết nối cho đến khi được cho phép lại.",
      "s.phones.allow": "Cho phép"
    }
  },
  "zh": {
    "strings": {
      "s.phones.usbBlockNotSaved": "手机已断开，但无法保存其 USB 屏蔽：代理重启后，其 USB 密钥将再次被接受",
      "s.phones.disconnect": "断开连接",
      "s.phones.disconnectConfirm": "断开这部手机，并在你允许之前阻止它再次连接？\n\n这也会更换 Wi-Fi 密钥：所有其他通过 Wi-Fi 连接的手机都需要重新配对。",
      "s.phones.disconnected": "手机已断开连接",
      "s.phones.allowed": "已允许手机重新连接",
      "s.phones.actionFailed": "操作失败",
      "s.phones.blockedTitle": "已断开的手机",
      "s.phones.blockedHint": "在再次允许之前禁止连接。",
      "s.phones.allow": "允许"
    }
  },
  "ja": {
    "strings": {
      "s.phones.usbBlockNotSaved": "電話を切断しましたが、USB のブロックを保存できませんでした。エージェントの再起動後、その USB キーは再び受け入れられます",
      "s.phones.disconnect": "切断",
      "s.phones.disconnectConfirm": "このスマートフォンを切断し、許可するまで再接続をブロックしますか？\n\nWi-Fi キーも変更されます。Wi-Fi でつながっている他のすべてのスマートフォンは再ペアリングが必要です。",
      "s.phones.disconnected": "スマートフォンを切断しました",
      "s.phones.allowed": "スマートフォンの再接続を許可しました",
      "s.phones.actionFailed": "操作に失敗しました",
      "s.phones.blockedTitle": "切断したスマートフォン",
      "s.phones.blockedHint": "再び許可されるまで接続をブロックします。",
      "s.phones.allow": "許可"
    }
  },
  "ko": {
    "strings": {
      "s.phones.usbBlockNotSaved": "휴대폰 연결을 끊었지만 USB 차단을 저장하지 못했습니다. 에이전트를 다시 시작하면 USB 키가 다시 허용됩니다",
      "s.phones.disconnect": "연결 끊기",
      "s.phones.disconnectConfirm": "이 휴대폰의 연결을 끊고 다시 허용할 때까지 연결을 차단할까요?\n\nWi-Fi 키도 바뀝니다. Wi-Fi로 연결된 다른 모든 휴대폰은 다시 페어링해야 합니다.",
      "s.phones.disconnected": "휴대폰 연결을 끊었습니다",
      "s.phones.allowed": "휴대폰의 재연결을 허용했습니다",
      "s.phones.actionFailed": "작업에 실패했습니다",
      "s.phones.blockedTitle": "연결을 끊은 휴대폰",
      "s.phones.blockedHint": "다시 허용할 때까지 연결이 차단됩니다.",
      "s.phones.allow": "허용"
    }
  },
  "id": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Ponsel diputus, tetapi blokir USB-nya tidak dapat disimpan: setelah agen dimulai ulang, kunci USB-nya diterima lagi",
      "s.phones.disconnect": "Putuskan",
      "s.phones.disconnectConfirm": "Putuskan ponsel ini dan blokir agar tidak tersambung lagi sampai Anda mengizinkannya?\n\nIni juga mengganti kunci Wi-Fi: semua ponsel lain lewat Wi-Fi perlu dipasangkan lagi.",
      "s.phones.disconnected": "Ponsel diputuskan",
      "s.phones.allowed": "Ponsel diizinkan tersambung lagi",
      "s.phones.actionFailed": "Tindakan gagal",
      "s.phones.blockedTitle": "Ponsel yang diputuskan",
      "s.phones.blockedHint": "Diblokir sampai diizinkan lagi.",
      "s.phones.allow": "Izinkan"
    }
  },
  "th": {
    "strings": {
      "s.phones.usbBlockNotSaved": "ตัดการเชื่อมต่อโทรศัพท์แล้ว แต่บันทึกการบล็อก USB ไม่ได้ หลังเอเจนต์รีสตาร์ต คีย์ USB ของโทรศัพท์จะถูกยอมรับอีกครั้ง",
      "s.phones.disconnect": "ตัดการเชื่อมต่อ",
      "s.phones.disconnectConfirm": "ตัดการเชื่อมต่อโทรศัพท์เครื่องนี้และบล็อกไม่ให้เชื่อมต่ออีกจนกว่าคุณจะอนุญาตใช่ไหม\n\nการทำเช่นนี้จะเปลี่ยนคีย์ Wi-Fi ด้วย: โทรศัพท์เครื่องอื่นทั้งหมดที่ใช้ Wi-Fi ต้องจับคู่ใหม่",
      "s.phones.disconnected": "ตัดการเชื่อมต่อโทรศัพท์แล้ว",
      "s.phones.allowed": "อนุญาตให้โทรศัพท์เชื่อมต่อใหม่แล้ว",
      "s.phones.actionFailed": "การดำเนินการล้มเหลว",
      "s.phones.blockedTitle": "โทรศัพท์ที่ตัดการเชื่อมต่อ",
      "s.phones.blockedHint": "ถูกบล็อกจนกว่าจะได้รับอนุญาตอีกครั้ง",
      "s.phones.allow": "อนุญาต"
    }
  },
  "uk": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Телефон від’єднано, але його блокування USB не вдалося зберегти: після перезапуску агента його USB-ключ знову прийматиметься",
      "s.phones.disconnect": "Від'єднати",
      "s.phones.disconnectConfirm": "Від'єднати цей телефон і заборонити йому підключатися, доки ви не дозволите?\n\nЦе також змінює ключ Wi-Fi: усі інші телефони через Wi-Fi доведеться з'єднати знову.",
      "s.phones.disconnected": "Телефон від'єднано",
      "s.phones.allowed": "Телефону дозволено підключитися знову",
      "s.phones.actionFailed": "Не вдалося виконати дію",
      "s.phones.blockedTitle": "Від'єднані телефони",
      "s.phones.blockedHint": "Підключення заборонено, доки його не буде дозволено знову.",
      "s.phones.allow": "Дозволити"
    }
  },
  "hi": {
    "strings": {
      "s.phones.usbBlockNotSaved": "फ़ोन डिस्कनेक्ट हो गया, लेकिन उसका USB ब्लॉक सहेजा नहीं जा सका: एजेंट के फिर से शुरू होने के बाद उसकी USB कुंजी फिर स्वीकार होगी",
      "s.phones.disconnect": "डिस्कनेक्ट करें",
      "s.phones.disconnectConfirm": "इस फ़ोन को डिस्कनेक्ट करें और जब तक आप अनुमति न दें, इसे फिर से कनेक्ट होने से रोकें?\n\nइससे Wi-Fi कुंजी भी बदल जाती है: Wi-Fi पर बाकी सभी फ़ोन को फिर से पेयर करना होगा।",
      "s.phones.disconnected": "फ़ोन डिस्कनेक्ट हो गया",
      "s.phones.allowed": "फ़ोन को फिर से कनेक्ट होने की अनुमति दी गई",
      "s.phones.actionFailed": "कार्रवाई विफल रही",
      "s.phones.blockedTitle": "डिस्कनेक्ट किए गए फ़ोन",
      "s.phones.blockedHint": "फिर से अनुमति मिलने तक कनेक्ट होने से रोका गया।",
      "s.phones.allow": "अनुमति दें"
    }
  },
  "cs": {
    "strings": {
      "s.phones.usbBlockNotSaved": "Telefon odpojen, ale jeho blokování USB se nepodařilo uložit: po restartu agenta bude jeho klíč USB znovu přijat",
      "s.phones.disconnect": "Odpojit",
      "s.phones.disconnectConfirm": "Odpojit tento telefon a blokovat jeho připojení, dokud ho znovu nepovolíte?\n\nTím se změní i klíč Wi-Fi: všechny ostatní telefony přes Wi-Fi bude nutné znovu spárovat.",
      "s.phones.disconnected": "Telefon odpojen",
      "s.phones.allowed": "Telefon se může znovu připojit",
      "s.phones.actionFailed": "Akce se nezdařila",
      "s.phones.blockedTitle": "Odpojené telefony",
      "s.phones.blockedHint": "Zablokováno, dokud nebude znovu povoleno.",
      "s.phones.allow": "Povolit"
    }
  },
  "ar": {
    "strings": {
      "s.phones.usbBlockNotSaved": "تم فصل الهاتف، لكن تعذّر حفظ حظر USB الخاص به: بعد إعادة تشغيل الوكيل، يُقبل مفتاح USB الخاص به من جديد",
      "s.phones.disconnect": "قطع الاتصال",
      "s.phones.disconnectConfirm": "هل تريد قطع اتصال هذا الهاتف ومنعه من الاتصال مجددًا حتى تسمح له؟\n\nسيؤدي هذا أيضًا إلى تغيير مفتاح Wi-Fi: يجب إقران جميع الهواتف الأخرى المتصلة عبر Wi-Fi من جديد.",
      "s.phones.disconnected": "تم قطع اتصال الهاتف",
      "s.phones.allowed": "تم السماح للهاتف بإعادة الاتصال",
      "s.phones.actionFailed": "فشل الإجراء",
      "s.phones.blockedTitle": "الهواتف المقطوع اتصالها",
      "s.phones.blockedHint": "ممنوع من الاتصال حتى يُسمح له مجددًا.",
      "s.phones.allow": "السماح"
    }
  },
  "fa": {
    "strings": {
      "s.phones.usbBlockNotSaved": "گوشی قطع شد، اما مسدودسازی USB آن ذخیره نشد: پس از راه‌اندازی دوباره ایجنت، کلید USB آن دوباره پذیرفته می‌شود",
      "s.phones.disconnect": "قطع اتصال",
      "s.phones.disconnectConfirm": "این گوشی قطع شود و تا وقتی اجازه نداده‌اید نتواند دوباره وصل شود؟\n\nاین کار کلید Wi-Fi را هم تغییر می‌دهد: همه گوشی‌های دیگر روی Wi-Fi باید دوباره جفت شوند.",
      "s.phones.disconnected": "گوشی قطع شد",
      "s.phones.allowed": "گوشی اجازه اتصال دوباره دارد",
      "s.phones.actionFailed": "عملیات ناموفق بود",
      "s.phones.blockedTitle": "گوشی‌های قطع‌شده",
      "s.phones.blockedHint": "تا وقتی دوباره اجازه داده نشود، نمی‌توانند وصل شوند.",
      "s.phones.allow": "اجازه دادن"
    }
  },
  "zh-Hant": {
    "strings": {
      "s.phones.usbBlockNotSaved": "手機已中斷連線，但無法儲存其 USB 封鎖：代理程式重新啟動後，其 USB 金鑰會再次被接受",
      "s.phones.disconnect": "中斷連線",
      "s.phones.disconnectConfirm": "要中斷這支手機的連線，並在你允許之前阻止它再次連線嗎？\n\n這也會更換 Wi-Fi 金鑰：所有其他透過 Wi-Fi 連線的手機都需要重新配對。",
      "s.phones.disconnected": "手機已中斷連線",
      "s.phones.allowed": "已允許手機重新連線",
      "s.phones.actionFailed": "操作失敗",
      "s.phones.blockedTitle": "已中斷連線的手機",
      "s.phones.blockedHint": "在再次允許之前禁止連線。",
      "s.phones.allow": "允許"
    }
  }
}));
