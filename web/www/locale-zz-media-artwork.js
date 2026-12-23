'use strict';
// Now Playing artwork settings. Loads after locale-zz-night.js for its deep merge.
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "tr": {
    "strings": {
      "s.mediaArt.title": "Şu an çalan parçanın kapağı",
      "s.mediaArt.origin": "Güvenilen kapak sunucusu",
      "s.mediaArt.hint": "PhoneBox’ın oynatıcının bildirdiği kapakları bu sunucudan almasına izin verin. Protokolü, sunucu adını ve bağlantı noktasını girin. Boş bırakırsanız yalnızca herkese açık HTTP(S) kaynakları kullanılır."
    }
  },
  "de": {
    "strings": {
      "s.mediaArt.title": "Cover der aktuellen Wiedergabe",
      "s.mediaArt.origin": "Vertrauenswürdiger Cover-Server",
      "s.mediaArt.hint": "Erlaubt PhoneBox, die vom Player gemeldeten Cover von diesem Server zu laden. Gib Protokoll, Host und Port an. Ohne Eintrag sind nur öffentliche HTTP(S)-Quellen erlaubt."
    }
  },
  "fr": {
    "strings": {
      "s.mediaArt.title": "Pochette du titre en cours",
      "s.mediaArt.origin": "Serveur de pochettes de confiance",
      "s.mediaArt.hint": "Autorisez PhoneBox à récupérer sur ce serveur les pochettes indiquées par le lecteur. Saisissez le protocole, l’hôte et le port. Laissez le champ vide pour autoriser uniquement les sources HTTP(S) publiques."
    }
  },
  "es": {
    "strings": {
      "s.mediaArt.title": "Carátula de la reproducción actual",
      "s.mediaArt.origin": "Servidor de carátulas de confianza",
      "s.mediaArt.hint": "Permite que PhoneBox obtenga de este servidor las carátulas que indica el reproductor. Introduce el protocolo, el servidor y el puerto. Deja el campo vacío para permitir solo fuentes HTTP(S) públicas."
    }
  },
  "it": {
    "strings": {
      "s.mediaArt.title": "Copertina del brano in riproduzione",
      "s.mediaArt.origin": "Server attendibile per le copertine",
      "s.mediaArt.hint": "Consenti a PhoneBox di scaricare da questo server le copertine indicate dal lettore. Inserisci protocollo, host e porta. Lascia vuoto il campo per consentire solo sorgenti HTTP(S) pubbliche."
    }
  },
  "pt": {
    "strings": {
      "s.mediaArt.title": "Capa da faixa em reprodução",
      "s.mediaArt.origin": "Servidor de capas de confiança",
      "s.mediaArt.hint": "Permite ao PhoneBox obter neste servidor as capas indicadas pelo leitor. Introduza o protocolo, o nome do servidor e a porta. Deixe o campo vazio para permitir apenas fontes HTTP(S) públicas."
    }
  },
  "pt-BR": {
    "strings": {
      "s.mediaArt.title": "Capa da faixa em reprodução",
      "s.mediaArt.origin": "Servidor confiável de capas",
      "s.mediaArt.hint": "Permita que o PhoneBox baixe deste servidor as capas indicadas pelo player. Informe o protocolo, o host e a porta. Deixe o campo em branco para permitir apenas fontes HTTP(S) públicas."
    }
  },
  "ro": {
    "strings": {
      "s.mediaArt.title": "Coperta piesei redate",
      "s.mediaArt.origin": "Server de încredere pentru coperte",
      "s.mediaArt.hint": "Permite aplicației PhoneBox să descarce de pe acest server copertele indicate de player. Introdu protocolul, gazda și portul. Lasă câmpul gol pentru a permite doar surse HTTP(S) publice."
    }
  },
  "nl": {
    "strings": {
      "s.mediaArt.title": "Hoesafbeelding van het huidige nummer",
      "s.mediaArt.origin": "Vertrouwde server voor hoesafbeeldingen",
      "s.mediaArt.hint": "Sta PhoneBox toe om de hoesafbeeldingen die de speler opgeeft van deze server op te halen. Vul het protocol, de hostnaam en de poort in. Laat het veld leeg om alleen openbare HTTP(S)-bronnen toe te staan."
    }
  },
  "pl": {
    "strings": {
      "s.mediaArt.title": "Okładka odtwarzanego utworu",
      "s.mediaArt.origin": "Zaufany serwer okładek",
      "s.mediaArt.hint": "Zezwól PhoneBox na pobieranie z tego serwera okładek wskazanych przez odtwarzacz. Podaj protokół, nazwę hosta i port. Pozostaw pole puste, aby zezwolić tylko na publiczne źródła HTTP(S)."
    }
  },
  "el": {
    "strings": {
      "s.mediaArt.title": "Εξώφυλλο τρέχουσας αναπαραγωγής",
      "s.mediaArt.origin": "Έμπιστος διακομιστής εξωφύλλων",
      "s.mediaArt.hint": "Επιτρέψτε στο PhoneBox να λαμβάνει από αυτόν τον διακομιστή τα εξώφυλλα που υποδεικνύει η εφαρμογή αναπαραγωγής. Εισαγάγετε το πρωτόκολλο, τον κεντρικό υπολογιστή και τη θύρα. Αφήστε το πεδίο κενό για να επιτρέπονται μόνο δημόσιες πηγές HTTP(S)."
    }
  },
  "vi": {
    "strings": {
      "s.mediaArt.title": "Ảnh bìa bản nhạc đang phát",
      "s.mediaArt.origin": "Máy chủ ảnh bìa đáng tin cậy",
      "s.mediaArt.hint": "Cho phép PhoneBox tải ảnh bìa do trình phát cung cấp từ máy chủ này. Nhập giao thức, tên máy chủ và cổng. Để trống nếu chỉ muốn cho phép các nguồn HTTP(S) công khai."
    }
  },
  "zh": {
    "strings": {
      "s.mediaArt.title": "正在播放的封面",
      "s.mediaArt.origin": "受信任的封面服务器",
      "s.mediaArt.hint": "允许 PhoneBox 从此服务器获取播放器提供的封面。请输入协议、主机名和端口。留空时仅允许访问公开的 HTTP(S) 来源。"
    }
  },
  "ja": {
    "strings": {
      "s.mediaArt.title": "再生中の曲のアートワーク",
      "s.mediaArt.origin": "信頼するアートワークサーバー",
      "s.mediaArt.hint": "プレーヤーが指定したアートワークを PhoneBox がこのサーバーから取得できるようにします。プロトコル、ホスト名、ポートを入力してください。空欄の場合は公開の HTTP(S) ソースのみ許可します。"
    }
  },
  "ko": {
    "strings": {
      "s.mediaArt.title": "현재 재생 중인 곡의 앨범 표지",
      "s.mediaArt.origin": "신뢰하는 앨범 표지 서버",
      "s.mediaArt.hint": "플레이어가 알려 준 앨범 표지를 PhoneBox가 이 서버에서 가져오도록 허용합니다. 프로토콜, 호스트 이름, 포트를 입력하세요. 비워 두면 공개 HTTP(S) 소스만 허용합니다."
    }
  },
  "id": {
    "strings": {
      "s.mediaArt.title": "Sampul lagu yang sedang diputar",
      "s.mediaArt.origin": "Server sampul tepercaya",
      "s.mediaArt.hint": "Izinkan PhoneBox mengambil sampul yang ditunjukkan pemutar dari server ini. Masukkan protokol, nama host, dan port. Kosongkan agar hanya sumber HTTP(S) publik yang diizinkan."
    }
  },
  "th": {
    "strings": {
      "s.mediaArt.title": "ภาพปกเพลงที่กำลังเล่น",
      "s.mediaArt.origin": "เซิร์ฟเวอร์ภาพปกที่เชื่อถือ",
      "s.mediaArt.hint": "อนุญาตให้ PhoneBox ดึงภาพปกที่โปรแกรมเล่นเพลงระบุจากเซิร์ฟเวอร์นี้ ป้อนโปรโตคอล ชื่อโฮสต์ และพอร์ต เว้นว่างไว้เพื่ออนุญาตเฉพาะแหล่ง HTTP(S) สาธารณะ"
    }
  },
  "uk": {
    "strings": {
      "s.mediaArt.title": "Обкладинка поточної композиції",
      "s.mediaArt.origin": "Довірений сервер обкладинок",
      "s.mediaArt.hint": "Дозвольте PhoneBox завантажувати з цього сервера обкладинки, які вказує програвач. Введіть протокол, ім’я хоста й порт. Залиште поле порожнім, щоб дозволити лише загальнодоступні джерела HTTP(S)."
    }
  },
  "hi": {
    "strings": {
      "s.mediaArt.title": "अभी चल रहे गाने की कवर छवि",
      "s.mediaArt.origin": "भरोसेमंद कवर छवि सर्वर",
      "s.mediaArt.hint": "PhoneBox को इस सर्वर से प्लेयर द्वारा बताई गई कवर छवियाँ लेने दें। प्रोटोकॉल, होस्ट का नाम और पोर्ट दर्ज करें। केवल सार्वजनिक HTTP(S) स्रोतों की अनुमति देने के लिए इसे खाली छोड़ें।"
    }
  },
  "cs": {
    "strings": {
      "s.mediaArt.title": "Obal právě přehrávané skladby",
      "s.mediaArt.origin": "Důvěryhodný server s obaly",
      "s.mediaArt.hint": "Povolte aplikaci PhoneBox stahovat z tohoto serveru obaly, které uvádí přehrávač. Zadejte protokol, název hostitele a port. Prázdné pole povolí pouze veřejné zdroje HTTP(S)."
    }
  },
  "ar": {
    "strings": {
      "s.mediaArt.title": "غلاف المقطع قيد التشغيل",
      "s.mediaArt.origin": "خادم أغلفة موثوق",
      "s.mediaArt.hint": "اسمح لـ PhoneBox بجلب الأغلفة التي يحددها المشغّل من هذا الخادم. أدخل البروتوكول واسم المضيف والمنفذ. اترك الحقل فارغًا للسماح بمصادر HTTP(S) العامة فقط."
    }
  },
  "fa": {
    "strings": {
      "s.mediaArt.title": "تصویر آهنگ در حال پخش",
      "s.mediaArt.origin": "سرور مورد اعتماد تصویر",
      "s.mediaArt.hint": "به PhoneBox اجازه می‌دهد تصویری را که پخش‌کننده شما گزارش می‌کند از این سرور بگیرد. طرح (scheme)، میزبان و درگاه آن را وارد کنید. برای اجازه دادن فقط به منابع عمومی HTTP(S) خالی بگذارید."
    }
  },
  "zh-Hant": {
    "strings": {
      "s.mediaArt.title": "目前播放的封面",
      "s.mediaArt.origin": "受信任的封面伺服器",
      "s.mediaArt.hint": "允許 PhoneBox 從這台伺服器取得播放器提供的封面。請輸入通訊協定、主機名稱和連接埠。留空時只允許使用公開的 HTTP(S) 來源。"
    }
  }
}));
