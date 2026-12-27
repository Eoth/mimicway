// A place keeps its postcode and, where needed, its state or province. The French lists keep their
// order because replaying a seed must still give the same names, streets and cities.
use super::Locale;

pub(super) struct Samples {
    pub first: &'static [&'static str],
    pub last: &'static [&'static str],
    pub streets: &'static [&'static str],
    pub places: &'static [(&'static str, &'static str, &'static str)],
}

// Draw the columns independently. Only the last three travel together. The French table
// has four extra name pairs, so a row may stop after the surname.
macro_rules! samples {
    ($($first:literal, $last:literal $(, $street:literal, $city:literal, $zip:literal, $region:literal)?;)+) => {
        &Samples {
            first: &[$($first),+],
            last: &[$($last),+],
            streets: &[$($($street,)?)+],
            places: &[$($(($city, $zip, $region),)?)+],
        }
    };
}

impl Locale {
    pub(super) fn samples(self) -> &'static Samples {
        match self {
            Self::Fr => samples! {
                "Alice", "Martin", "de la Republique", "Paris", "75001", "";
                "Bob", "Bernard", "Victor Hugo", "Marseille", "13001", "";
                "Claire", "Dubois", "Jean Jaures", "Lyon", "69001", "";
                "David", "Thomas", "du General de Gaulle", "Toulouse", "31000", "";
                "Emma", "Robert", "Pasteur", "Nice", "06000", "";
                "François", "Richard", "des Lilas", "Nantes", "44000", "";
                "Gabrielle", "Petit", "du Commerce", "Montpellier", "34000", "";
                "Hugo", "Durand", "Gambetta", "Strasbourg", "67000", "";
                "Isabelle", "Leroy", "de la Liberte", "Bordeaux", "33000", "";
                "Julien", "Moreau", "Voltaire", "Lille", "59000", "";
                "Karine", "Simon", "Emile Zola", "Rennes", "35000", "";
                "Lucas", "Laurent", "des Roses", "Reims", "51100", "";
                "Marie", "Lefebvre", "du Marechal Foch", "Saint-Etienne", "42000", "";
                "Nicolas", "Michel", "de la Paix", "Toulon", "83000", "";
                "Olivia", "Garcia", "Saint-Michel", "Le Havre", "76600", "";
                "Pierre", "David", "des Champs", "Grenoble", "38000", "";
                "Quentin", "Bertrand", "Clemenceau", "Dijon", "21000", "";
                "Rose", "Roux", "Pierre Curie", "Angers", "49000", "";
                "Sophie", "Vincent", "de Verdun", "Nimes", "30000", "";
                "Thomas", "Fournier", "du Moulin", "Clermont-Ferrand", "63000", "";
                "Ursule", "Morel";
                "Victor", "Girard";
                "Wendy", "Andre";
                "Xavier", "Mercier";
            },
            Self::Us => samples! {
                "James", "Smith", "Main Street", "Washington", "20001", "DC";
                "Ava", "Johnson", "Maple Avenue", "New York", "10001", "NY";
                "Noah", "Williams", "Oak Lane", "Los Angeles", "90012", "CA";
                "Mia", "Brown", "Park Avenue", "Chicago", "60601", "IL";
                "Ethan", "Davis", "Pine Street", "Houston", "77002", "TX";
                "Sophia", "Miller", "Cedar Road", "Phoenix", "85004", "AZ";
                "Mason", "Wilson", "Lake Drive", "Philadelphia", "19103", "PA";
                "Isabella", "Moore", "Broad Street", "San Diego", "92101", "CA";
                "Liam", "Taylor", "Elm Street", "Dallas", "75201", "TX";
                "Charlotte", "Anderson", "Sunset Drive", "Austin", "78701", "TX";
                "Logan", "Thomas", "Washington Avenue", "Seattle", "98101", "WA";
                "Harper", "Jackson", "Market Street", "Denver", "80202", "CO";
                "Henry", "White", "Hill Road", "Boston", "02108", "MA";
                "Amelia", "Harris", "River Lane", "Miami", "33130", "FL";
                "Jackson", "Martin", "Lincoln Avenue", "Atlanta", "30303", "GA";
                "Evelyn", "Thompson", "Cherry Lane", "Portland", "97205", "OR";
                "Elijah", "Garcia", "Walnut Street", "Detroit", "48226", "MI";
                "Madison", "Robinson", "Franklin Street", "Minneapolis", "55401", "MN";
                "Benjamin", "Clark", "Forest Drive", "Nashville", "37201", "TN";
                "Abigail", "Lewis", "Madison Avenue", "San Francisco", "94102", "CA";
            },
            Self::Gb => samples! {
                "Oliver", "Jones", "High Street", "London", "SW1A 1AA", "";
                "Amelia", "Smith", "Station Road", "Birmingham", "B1 1BB", "";
                "George", "Taylor", "Church Lane", "Manchester", "M1 1AE", "";
                "Poppy", "Brown", "Victoria Road", "Liverpool", "L1 8JQ", "";
                "Harry", "Wilson", "London Road", "Edinburgh", "EH1 1YZ", "";
                "Charlotte", "Davies", "Mill Lane", "Glasgow", "G1 1XW", "";
                "Jack", "Evans", "Park Road", "Bristol", "BS1 5TR", "";
                "Sophie", "Thomas", "Kings Road", "Leeds", "LS1 1UR", "";
                "William", "Roberts", "Queens Road", "Cardiff", "CF10 1EP", "";
                "Florence", "Walker", "Manor Close", "Belfast", "BT1 5GS", "";
                "Arthur", "Wright", "New Street", "Oxford", "OX1 1BX", "";
                "Isla", "Thompson", "Bridge Street", "Cambridge", "CB2 1RB", "";
                "Thomas", "Robinson", "West Street", "York", "YO1 7HH", "";
                "Emily", "Hughes", "Grove Road", "Brighton", "BN1 1EE", "";
                "Oscar", "Edwards", "The Lane", "Reading", "RG1 1LZ", "";
                "Daisy", "Green", "Castle Street", "Sheffield", "S1 2HH", "";
                "Henry", "Hall", "Springfield Road", "Norwich", "NR2 1NH", "";
                "Alice", "Wood", "Orchard Close", "Leicester", "LE1 5FQ", "";
                "Alfie", "Clarke", "Green Lane", "Bath", "BA1 1LZ", "";
                "Grace", "Turner", "Abbey Way", "Nottingham", "NG1 2DT", "";
            },
            Self::De => samples! {
                "Lukas", "Müller", "Hauptstraße", "Berlin", "10115", "";
                "Anna", "Schmidt", "Bahnhofstraße", "Hamburg", "20095", "";
                "Felix", "Schneider", "Gartenweg", "München", "80331", "";
                "Lena", "Fischer", "Kirchplatz", "Köln", "50667", "";
                "Jonas", "Weber", "Dorfstraße", "Frankfurt am Main", "60311", "";
                "Emilia", "Meyer", "Bergstraße", "Stuttgart", "70173", "";
                "Leon", "Wagner", "Schulstraße", "Düsseldorf", "40213", "";
                "Hannah", "Becker", "Lindenweg", "Leipzig", "04109", "";
                "Paul", "Schulz", "Parkstraße", "Dortmund", "44135", "";
                "Mia", "Hoffmann", "Rosenweg", "Essen", "45127", "";
                "Maximilian", "Schäfer", "Marktplatz", "Bremen", "28195", "";
                "Laura", "Koch", "Waldweg", "Dresden", "01067", "";
                "Elias", "Bauer", "Mühlenstraße", "Hannover", "30159", "";
                "Lea", "Richter", "Goethestraße", "Nürnberg", "90402", "";
                "Moritz", "Klein", "Schillerstraße", "Bonn", "53111", "";
                "Johanna", "Wolf", "Ringstraße", "Münster", "48143", "";
                "Finn", "Schröder", "Mozartstraße", "Augsburg", "86150", "";
                "Clara", "Neumann", "Feldweg", "Aachen", "52062", "";
                "Jakob", "Schwarz", "Brunnenplatz", "Mainz", "55116", "";
                "Charlotte", "Zimmermann", "Wiesenweg", "Kiel", "24103", "";
            },
            Self::Es => samples! {
                "José", "García", "Calle Mayor", "Madrid", "28001", "";
                "María", "Rodríguez", "Calle de la Paz", "Barcelona", "08001", "";
                "Alejandro", "González", "Avenida del Parque", "Valencia", "46001", "";
                "Lucía", "Fernández", "Plaza Mayor", "Sevilla", "41001", "";
                "Javier", "López", "Calle Real", "Zaragoza", "50001", "";
                "Carmen", "Martínez", "Calle del Sol", "Málaga", "29001", "";
                "Pablo", "Sánchez", "Calle de la Luna", "Murcia", "30001", "";
                "Sofía", "Pérez", "Paseo del Prado", "Palma", "07001", "";
                "Miguel", "Gómez", "Avenida de España", "Bilbao", "48001", "";
                "Marta", "Martín", "Plaza de la Iglesia", "Alicante", "03001", "";
                "Daniel", "Jiménez", "Calle Nueva", "Córdoba", "14001", "";
                "Paula", "Ruiz", "Calle del Río", "Valladolid", "47001", "";
                "Carlos", "Hernández", "Calle de las Flores", "Vigo", "36201", "";
                "Ana", "Díaz", "Calle del Carmen", "Granada", "18001", "";
                "Diego", "Moreno", "Calle de San Juan", "Oviedo", "33001", "";
                "Isabel", "Muñoz", "Avenida de la Constitución", "Santander", "39001", "";
                "Sergio", "Álvarez", "Calle del Norte", "Salamanca", "37001", "";
                "Alba", "Romero", "Paseo de la Alameda", "Toledo", "45001", "";
                "Manuel", "Alonso", "Calle Ancha", "Cádiz", "11001", "";
                "Elena", "Gutiérrez", "Plaza del Mercado", "Burgos", "09001", "";
            },
            Self::It => samples! {
                "Giulia", "Rossi", "Via Roma", "Roma", "00184", "RM";
                "Marco", "Russo", "Via Garibaldi", "Milano", "20121", "MI";
                "Sofia", "Ferrari", "Corso Italia", "Napoli", "80132", "NA";
                "Luca", "Esposito", "Via Verdi", "Torino", "10121", "TO";
                "Bianca", "Bianchi", "Via Dante", "Palermo", "90133", "PA";
                "Alessandro", "Romano", "Piazza del Popolo", "Genova", "16121", "GE";
                "Alice", "Colombo", "Via Mazzini", "Bologna", "40121", "BO";
                "Leonardo", "Ricci", "Viale Europa", "Firenze", "50122", "FI";
                "Ginevra", "Marino", "Via Milano", "Bari", "70121", "BA";
                "Lorenzo", "Greco", "Via Torino", "Catania", "95124", "CT";
                "Martina", "Bruno", "Via Marconi", "Venezia", "30124", "VE";
                "Matteo", "Gallo", "Via Venezia", "Verona", "37121", "VR";
                "Chiara", "Conti", "Via Cavour", "Messina", "98122", "ME";
                "Francesco", "De Luca", "Via delle Rose", "Padova", "35121", "PD";
                "Anna", "Costa", "Piazza della Libertà", "Trieste", "34121", "TS";
                "Andrea", "Giordano", "Via della Chiesa", "Brescia", "25121", "BS";
                "Elena", "Mancini", "Via Manzoni", "Parma", "43121", "PR";
                "Giuseppe", "Rizzo", "Viale dei Pini", "Modena", "41121", "MO";
                "Sara", "Lombardi", "Via Napoli", "Pisa", "56125", "PI";
                "Davide", "Moretti", "Via del Corso", "Perugia", "06121", "PG";
            },
        }
    }
}
